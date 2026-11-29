//! Port of tests/plugin-final-fixes.test.ts
//! hub_find_output (`findTool`) arrived with Task 25. Where a TS case calls it, the exec and store halves are one test and the find-tool half
//! another (`..._find_tool_half`); "find clips an old long label" is only about the find tool.
#[path = "common/sdk.rs"]
mod sdk;

use ctxhub_plugin::output_store::{FindOpts, Put, Store};
use ctxhub_plugin::tools::exec::exec_tool;
use ctxhub_plugin::tools::{ToolCtx, ToolStore};
use serde_json::{json, Value};
use std::path::PathBuf;

struct Fix {
    _env: sdk::EnvGuard,
    _dirs: (tempfile::TempDir, tempfile::TempDir),
    work: PathBuf,
    st: Store,
}

fn fix() -> Fix {
    let (c, w) = (
        tempfile::Builder::new()
            .prefix("ctxhub-cfg-")
            .tempdir()
            .unwrap(),
        tempfile::Builder::new()
            .prefix("ctxhub-work-")
            .tempdir()
            .unwrap(),
    );
    let (cfg, work) = (
        std::fs::canonicalize(c.path()).unwrap(),
        std::fs::canonicalize(w.path()).unwrap(),
    );
    std::fs::write(
        cfg.join("config.json"),
        json!({"server_url": "http://127.0.0.1:1", "mode": "remote", "install_dir": ""})
            .to_string(),
    )
    .unwrap();
    let env = sdk::EnvGuard::new(&cfg, &cfg.join("home"));
    let st = Store::open(&cfg.join("sandbox")).unwrap();
    Fix {
        _env: env,
        _dirs: (c, w),
        work,
        st,
    }
}

impl Fix {
    /// `execTool(args, ctx)`: the reply's JSON (an error is a panic here, as `r.isError` was falsy in every TS case that goes on to read it).
    fn exec(&self, args: Value) -> Value {
        let get = || Some(&self.st as &dyn ToolStore);
        let r = exec_tool(&args, &ToolCtx::new(&self.work, &self.work, "s", &get));
        assert!(!r.is_error, "{}", r.text);
        serde_json::from_str(&r.text).unwrap()
    }

    fn id_of(&self, args: Value) -> String {
        self.exec(args)["id"].as_str().unwrap().to_string()
    }

    /// Like the TS `id` that may be undefined (a bare-CR script prints too little to be stored): no id searches the whole store.
    fn id_if_stored(&self, args: Value) -> Option<String> {
        self.exec(args)["id"].as_str().map(String::from)
    }

    /// `findTool(args, ctx)` (no hub call: the TS ctx has no `callHub`).
    fn find_tool(&self, args: Value) -> ctxhub_plugin::tools::ToolResult {
        let get = || Some(&self.st as &dyn ToolStore);
        ctxhub_plugin::tools::find::find_tool(
            &args,
            &ToolCtx::new(&self.work, &self.work, "s", &get),
        )
    }

    fn find(
        &self,
        q: &str,
        id: &str,
        max_bytes: Option<usize>,
    ) -> Vec<ctxhub_plugin::output_store::StoreHit> {
        self.find_in(q, Some(id), max_bytes)
    }

    fn find_in(
        &self,
        q: &str,
        id: Option<&str>,
        max_bytes: Option<usize>,
    ) -> Vec<ctxhub_plugin::output_store::StoreHit> {
        self.st
            .search(
                q,
                &FindOpts {
                    id: id.map(String::from),
                    max_bytes,
                    ..Default::default()
                },
            )
            .unwrap()
            .hits
    }
}

const NEEDLE_SCRIPT: &str = r#"for i in $(seq 1 2000); do if [ $i = 1400 ]; then echo "ERROR needle-xyz failed at step $i"; else echo "ok row number $i padding padding"; fi; done"#;

fn sh_intent(code: &str, intent: &str) -> Value {
    json!({"language": "shell", "code": code, "intent": intent})
}

mod f1_an_over_budget_hit_keeps_the_matched_term {
    use super::*;

    #[test]
    fn hub_find_output_cuts_a_window_around_the_term_with_and_without_id() {
        // store half: the raw hit has the term far from its head, which is why the find tool has to cut a window
        let f = fix();
        let id = f.id_of(sh_intent(NEEDLE_SCRIPT, "x"));
        let raw = f.find("needle-xyz", &id, None);
        assert!(raw[0].text.find("needle-xyz").unwrap() > 2000);
    }

    #[test]
    fn hub_find_output_cuts_a_window_around_the_term_with_and_without_id_find_tool_half() {
        let f = fix();
        let id = f.id_of(sh_intent(NEEDLE_SCRIPT, "x"));
        for args in [
            json!({"q": "needle-xyz"}),
            json!({"q": "needle-xyz", "id": id}),
        ] {
            let found = f.find_tool(args);
            assert!(!found.is_error, "{}", found.text);
            let v: Value = serde_json::from_str(&found.text).unwrap();
            assert!(
                v["output"]["hits"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|h| h["text"].as_str().unwrap().contains("needle-xyz")),
                "{}",
                found.text
            );
        }
    }

    #[test]
    fn store_find_with_a_small_max_bytes_keeps_the_term_falls_back_to_the_head() {
        let f = fix();
        let id = f.id_of(sh_intent(NEEDLE_SCRIPT, "x"));
        let hit = f.find("needle-xyz", &id, Some(600)).remove(0);
        assert!(hit.text.contains("needle-xyz"));
        assert!(
            serde_json::to_string(&json!({"hits": [hit]}))
                .unwrap()
                .len()
                <= 600
        );
        let head = f.find("padding", &id, Some(600)).remove(0);
        assert!(!head.text.is_empty());
    }
}

mod f2_a_long_script_does_not_become_a_long_label {
    use super::*;

    #[test]
    fn five_thousand_char_script_exec_then_find_with_and_without_id_stay_within_4096_bytes() {
        let f = fix();
        let code = format!(
            "# {}\nfor i in $(seq 1 3000); do echo line-$i; done",
            "x".repeat(5000)
        );
        let id = f.id_of(sh_intent(&code, "line-2999"));
        let label = f.find("line-2999", &id, None)[0].label.clone();
        assert!(label.encode_utf16().count() <= 160, "{}", label.len());
        assert!(
            regex::Regex::new(r"^hub_exec shell \[[0-9a-f]{8}\] # x+")
                .unwrap()
                .is_match(&label),
            "{label}"
        );
    }

    #[test]
    fn five_thousand_char_script_exec_then_find_with_and_without_id_stay_within_4096_bytes_find_tool_half(
    ) {
        let f = fix();
        let code = format!(
            "# {}\nfor i in $(seq 1 3000); do echo line-$i; done",
            "x".repeat(5000)
        );
        let id = f.id_of(sh_intent(&code, "line-2999"));
        for args in [
            json!({"q": "line-2999", "id": id}),
            json!({"q": "line-2999"}),
        ] {
            let found = f.find_tool(args);
            assert!(!found.is_error, "{}", found.text);
            assert!(found.text.len() <= 4096, "{}", found.text.len());
        }
    }

    #[test]
    fn the_label_is_masked_before_it_is_cut_no_token_characters_survive() {
        let f = fix();
        let token = format!("eyJhbGciOiJIUzI1NiJ9{}Zz", "AbCdEf0123456789".repeat(3));
        let line = format!("curl -H 'Authorization: Bearer {token}' https://x");
        let pad = format!("echo {}; ", "y".repeat(60));
        let first = format!("{pad}{line}"); // token straddles char 120
        let at = first.find(&token).unwrap();
        assert!(at < 120);
        assert!(at + token.len() > 120);
        let id = f.id_of(sh_intent(&format!("{first}\nseq 1 3000"), "x"));
        let label = f.find("1", &id, None)[0].label.clone();
        assert!(
            !regex::Regex::new(r"eyJ|AbCdEf|Zz")
                .unwrap()
                .is_match(&label),
            "{label}"
        );
        assert!(label.encode_utf16().count() <= 150);
    }

    #[test]
    fn a_crlf_or_bare_cr_first_line_has_no_r_and_ends_at_the_break() {
        let f = fix();
        let ends = regex::Regex::new(r"\] echo first-line$").unwrap();
        for nl in ["\r\n", "\r"] {
            let id = f.id_if_stored(sh_intent(&format!("echo first-line{nl}seq 1 3000"), "x"));
            let label = f.find_in("1", id.as_deref(), None)[0].label.clone();
            assert!(ends.is_match(&label), "{label:?}");
        }
    }

    #[test]
    fn find_clips_an_old_long_label() {
        let f = fix();
        f.st.put(&Put::new(
            "s",
            &"L".repeat(5000),
            &"needle-label ".repeat(900),
        ))
        .unwrap();
        let found = f.find_tool(json!({"q": "needle-label"}));
        assert!(!found.is_error, "{}", found.text);
        assert!(found.text.len() <= 4096, "{}", found.text.len());
    }
}
