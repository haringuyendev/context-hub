//! Port of tests/engine-graph-contracts.test.ts
mod common;

use common::{context_of, fixture, fixtures};
use ctxhub_core::format::{GContract, GRoute};
use ctxhub_index::contracts::contracts;
use ctxhub_index::frameworks::all;
use ctxhub_index::resolve::{graph_symbols, ParsedFiles};

/// Only the .cs/.ts/.tsx files of a fixture repo.
fn repo_context(dir: &str) -> ParsedFiles {
    let sources: Vec<(String, String)> = fixture(&fixtures().join(dir))
        .into_iter()
        .filter(|(f, _)| f.ends_with(".cs") || f.ends_with(".ts") || f.ends_with(".tsx"))
        .collect();
    context_of(&sources)
}

fn run(ctx: &ParsedFiles, routes: &[GRoute]) -> Vec<GContract> {
    contracts(ctx, routes)
}

fn consumers(ctx: &ParsedFiles) -> Vec<GContract> {
    run(ctx, &[])
        .into_iter()
        .filter(|c| c.role == "consumer")
        .collect()
}

fn pairs(ctx: &ParsedFiles) -> Vec<String> {
    let mut out: Vec<String> = consumers(ctx)
        .iter()
        .map(|c| format!("{} {}", c.verb, c.path))
        .collect();
    out.sort();
    out
}

fn name_of(ctx: &ParsedFiles, id: &str) -> Option<String> {
    graph_symbols(ctx)
        .into_iter()
        .find(|s| s.id == id)
        .map(|s| s.name)
}

#[test]
fn every_route_becomes_a_provider_contract() {
    let ctx = repo_context("mini-his");
    let mut routes = Vec::new();
    for f in all() {
        if f.detect(&ctx) {
            routes.extend(f.routes(&ctx));
        }
    }
    assert!(!routes.is_empty());
    let providers: Vec<GContract> = run(&ctx, &routes)
        .into_iter()
        .filter(|c| c.role == "provider")
        .collect();
    assert_eq!(providers.len(), routes.len());
    for r in &routes {
        assert!(providers.contains(&GContract {
            role: "provider".into(),
            verb: r.verb.clone(),
            path: r.path.clone(),
            symbol: r.handler.clone()
        }));
    }
}

#[test]
fn his_client_in_mini_ts_is_a_consumer_of_post_api_m02f00720_cuprescription() {
    let ctx = repo_context("mini-ts");
    let found: Vec<GContract> = consumers(&ctx)
        .into_iter()
        .filter(|c| c.path == "/api/m02f00720/cuprescription")
        .collect();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].verb, "POST");
    let sym = graph_symbols(&ctx)
        .into_iter()
        .find(|s| s.id == found[0].symbol)
        .unwrap();
    assert_eq!(sym.file, "src/api/his-client.ts");
    assert_eq!(sym.name, "sendPrescription");
}

#[test]
fn a_base_url_constant_in_the_same_file_is_joined_to_the_path() {
    let ctx = context_of(&[(
        "src/a.ts",
        [
            r#"const API = "https://svc.example.test/v1";"#,
            "export function load() {",
            r#"  return axios.get(API + "/Users/:id");"#,
            "}",
        ]
        .join("\n"),
    )]);
    let got: Vec<(String, String)> = consumers(&ctx)
        .into_iter()
        .map(|c| (c.verb, c.path))
        .collect();
    assert_eq!(got, [("GET".to_string(), "/v1/users/{}".to_string())]);
}

#[test]
fn a_url_from_process_env_or_configuration_is_dropped() {
    let ctx = context_of(&[
        (
            "src/b.ts",
            [
                "const BASE = process.env.API_URL;",
                "export async function a() { return fetch(`${BASE}/api/x`); }",
                "export async function b() { return fetch(process.env.OTHER_URL + '/api/y'); }",
                "export async function c() { return fetch(`${import.meta.env.VITE_URL}/api/z`); }",
            ]
            .join("\n"),
        ),
        (
            "src/C.cs",
            [
                "class C {",
                "  string _u;",
                "  async Task A(HttpClient http) { await http.GetAsync(_config[\"Url\"] + \"/api/q\"); }",
                "}",
            ]
            .join("\n"),
        ),
    ]);
    assert_eq!(consumers(&ctx), []);
}

#[test]
fn a_csharp_httpclient_postasync_with_a_constant_path_is_a_consumer() {
    let ctx = context_of(&[(
        "Svc/Client.cs",
        [
            "namespace Svc;",
            "public class Client {",
            "  private const string Base = \"http://his.test\";",
            "  public async Task Send(HttpClient http) {",
            "    await http.PostAsync(\"/api/Orders/Create\", null);",
            "    await http.GetAsync($\"{Base}/api/Orders/{id}\");",
            "  }",
            "}",
        ]
        .join("\n"),
    )]);
    assert_eq!(
        pairs(&ctx),
        ["GET /api/orders/{}", "POST /api/orders/create"]
    );
    for c in consumers(&ctx) {
        assert_eq!(name_of(&ctx, &c.symbol).as_deref(), Some("Send"));
    }
}

#[test]
fn a_constant_that_is_not_path_like_is_not_a_url() {
    let ctx = context_of(&[
        (
            "S.cs",
            "class S { async Task A(ICache cache, Db db, HttpClient h) { await cache.GetStringAsync(\"user-profile\"); await db.DeleteAsync(\"abc\"); await h.GetAsync(\"/api/ok\"); } }",
        ),
        ("s.ts", "export async function f() { await fetch(\"user-profile\"); await axios.get(\"abc\"); await fetch(\"/api/ts\"); }"),
    ]);
    assert_eq!(pairs(&ctx), ["GET /api/ok", "GET /api/ts"]);
}

#[test]
fn calls_inside_comments_are_ignored_and_line_numbers_hold() {
    let ctx = context_of(&[
        (
            "c.ts",
            [
                r#"// fetch("/api/line")"#,
                r#"/* fetch("/api/block")"#,
                r#"   axios.get("/api/block2") */"#,
                "export async function real() {",
                r#"  return fetch("/api/real"); // fetch("/api/trail")"#,
                "}",
            ]
            .join("\n"),
        ),
        (
            "C.cs",
            [
                "class C {",
                r#"  // await h.GetAsync("/api/cs-comment");"#,
                r#"  async Task M(HttpClient h) { await h.GetAsync("/api/cs-real"); }"#,
                "}",
            ]
            .join("\n"),
        ),
    ]);
    assert_eq!(pairs(&ctx), ["GET /api/cs-real", "GET /api/real"]);
    let real = consumers(&ctx)
        .into_iter()
        .find(|c| c.path == "/api/real")
        .unwrap();
    assert_eq!(name_of(&ctx, &real.symbol).as_deref(), Some("real"));
}

#[test]
fn a_fetch_whose_method_is_not_a_literal_is_dropped_plain_fetch_stays_get() {
    let ctx = context_of(&[(
        "m.ts",
        [
            "export async function a(m: string, opts: RequestInit) {",
            r#"  await fetch("/api/dyn", { method: m });"#,
            r#"  await fetch("/api/short", { method });"#,
            r#"  await fetch("/api/opts", opts);"#,
            r#"  await fetch("/api/spread", { ...opts });"#,
            r#"  await fetch("/api/plain");"#,
            r#"  await fetch("/api/del", { method: "delete", headers: {} });"#,
            "}",
        ]
        .join("\n"),
    )]);
    assert_eq!(pairs(&ctx), ["DELETE /api/del", "GET /api/plain"]);
}

#[test]
fn a_member_fetch_is_not_http_unless_the_receiver_is_window_globalthis_or_self() {
    let ctx = context_of(&[(
        "f.ts",
        [
            "export async function a(cache: any) {",
            r#"  await cache.fetch("/api/cache");"#,
            r#"  await window.fetch("/api/win");"#,
            r#"  await globalThis.fetch("/api/glob", { method: "PUT" });"#,
            r#"  await self.fetch("/api/self");"#,
            "}",
        ]
        .join("\n"),
    )]);
    assert_eq!(
        pairs(&ctx),
        ["GET /api/self", "GET /api/win", "PUT /api/glob"]
    );
}

/// A large TS file of ordinary lines: the HTTP-call pattern once ran in a backtracking engine and took minutes on
/// a 500 KB file of a real repo (no output, no progress). The scan must stay quick on any size.
#[test]
fn a_700_kb_file_is_scanned_for_http_calls_in_seconds() {
    let mut seed: u64 = 1;
    let mut next = move || {
        seed = (seed * 1_103_515_245 + 12_345) % 2_147_483_648;
        seed as usize
    };
    let alphabet: Vec<char> = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJ_$".chars().collect();
    let word = |next: &mut dyn FnMut() -> usize| -> String {
        let n = 3 + next() % 8;
        (0..n).map(|_| alphabet[next() % alphabet.len()]).collect()
    };
    let mut text = String::new();
    while text.len() < 700_000 {
        let (a, b, c) = (word(&mut next), word(&mut next), word(&mut next));
        let line = match next() % 6 {
            0 => format!("  const {a} = await this.{b}.{c}({a}, {{ {b}: {c} }});\n"),
            1 => format!("  // Tính năng {a} – xử lý “{b}” {c}\n"),
            2 => format!("  if ({a}.length === 0) return {{ error: `{b} ${{{c}}} not found` }};\n"),
            3 => format!(
                "  const {a} = {b}.map((c: any) => ({{ id: c.id || c[0], label: c.{c} }}));\n"
            ),
            4 => format!("  RETURN c.{a} AS {b}, c.{c} AS {a}\n"),
            _ => format!("export async function {a}({b}: string): Promise<{c}> {{\n"),
        };
        text.push_str(&line);
    }
    text.push_str("export async function load() { return fetch('/api/orders'); }\n");
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut files = ctxhub_index::resolve::ParsedFiles::default();
        files.sources.insert("src/big.ts".into(), text);
        let _ = tx.send(ctxhub_index::contracts::contracts(&files, &[]));
    });
    let found = rx
        .recv_timeout(std::time::Duration::from_secs(10))
        .expect("the scan took over 10 s");
    assert!(
        found
            .iter()
            .any(|c| c.role == "consumer" && c.path == "/api/orders"),
        "{found:?}"
    );
}
