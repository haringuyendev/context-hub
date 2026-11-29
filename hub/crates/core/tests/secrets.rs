//! Port of tests/engine-secrets.test.ts
use ctxhub_core::secrets::{contains_secret, redact, redact_lines, scan_secrets, SecretHit};

// Samples are assembled at runtime so this file itself never looks like a secret.
fn cases() -> Vec<(&'static str, String, String)> {
    let aws = format!("AKIA{}", "ABCDEFGHIJKLMNOP");
    let pem = format!("-----BEGIN RSA {}", "PRIVATE KEY-----");
    let bearer = format!("Bearer {}", "abcdefghijklmnopqrstuvwxyz0123");
    vec![
        (
            "aws_key",
            format!("var k = \"{aws}\";"),
            format!("var k = \"{aws}\"; // example"),
        ),
        ("private_key", pem.clone(), format!("{pem} placeholder")),
        (
            "password_assign",
            "password = \"supersecret123\"".into(),
            "password = \"supersecret123\" // example".into(),
        ),
        (
            "connection_string",
            "Server=db;Database=his;User Id=sa;Password=Hunter22;".into(),
            "Server=xxx;Database=his;Password=Hunter22;".into(),
        ),
        (
            "bearer",
            format!("Authorization: {bearer}"),
            format!("Authorization: {bearer} example"),
        ),
    ]
}

fn hit(line: usize, rule: &str) -> SecretHit {
    SecretHit {
        line,
        rule: rule.to_string(),
    }
}

#[test]
fn matches_and_is_skipped_on_an_example_line() {
    for (rule, hit_text, ignored) in cases() {
        let found: Vec<SecretHit> = scan_secrets(&format!("ok\n{hit_text}\n"))
            .into_iter()
            .filter(|h| h.rule == rule)
            .collect();
        assert_eq!(found, vec![hit(2, rule)], "{rule}");
        assert_eq!(scan_secrets(&ignored), vec![], "{rule} ignored");
    }
}

#[test]
fn password_assign_is_case_insensitive_and_needs_8_plus_characters() {
    assert_eq!(
        scan_secrets("API_KEY: 'abcdefgh12'"),
        vec![hit(1, "password_assign")]
    );
    assert_eq!(scan_secrets("Pwd=short"), vec![]);
}

#[test]
fn password_assign_ignores_csharp_literal_keywords_as_the_value() {
    assert_eq!(
        scan_secrets("Task Handle(Q q, CancellationToken cancellationToken = default)"),
        vec![]
    );
    assert_eq!(scan_secrets("string token = null;"), vec![]);
    assert_eq!(scan_secrets("var apiKey = String.Empty;"), vec![]);
    assert_eq!(
        scan_secrets("password = \"defaultpass123\""),
        vec![hit(1, "password_assign")]
    );
    assert_eq!(
        scan_secrets("token = defaultTokenValue123"),
        vec![hit(1, "password_assign")]
    );
    // a keyword match does not hide a real one later on the same line
    assert_eq!(
        scan_secrets(
            "f(CancellationToken cancellationToken = default, string pwd = \"hunter2222\")"
        ),
        vec![hit(1, "password_assign")]
    );
}

#[test]
fn redact_lines_replaces_each_hit_line_with_the_marker_and_keeps_the_line_count() {
    let text = "{\r\n  ok();\r\n  var pwd = \"supersecret123\";\r\n}";
    let out = redact_lines(text, |rule| format!("/* [ctxhub: redacted {rule}] */"));
    assert_eq!(out.hits, vec![hit(3, "password_assign")]);
    assert_eq!(
        out.text,
        "{\r\n  ok();\r\n/* [ctxhub: redacted password_assign] */\r\n}"
    );
    assert_eq!(scan_secrets(&out.text), vec![]);
    let clean = redact_lines("clean", |_| "x".to_string());
    assert_eq!((clean.text.as_str(), clean.hits.len()), ("clean", 0));
}

#[test]
fn clean_text_has_no_hits() {
    assert_eq!(
        scan_secrets("var id = await _service.Save(request);\nreturn Ok(id);"),
        vec![]
    );
}

#[test]
fn redact_and_contains_secret_use_the_standard_marker() {
    let r = redact("a\npassword = \"supersecret123\"\nb");
    assert_eq!(
        (r.text.as_str(), r.count),
        ("a\n[ctxhub: redacted password_assign]\nb", 1)
    );
    assert!(contains_secret("pwd = \"supersecret123\""));
    assert!(!contains_secret("fine"));
}
