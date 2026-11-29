//! Port of tests/server-hint.test.ts, the "searchTerm" cases (the function lives in plugin/core/events/search.ts; the rest of that file is crates/server/tests/hint.rs).
use ctxhub_plugin::events::search::search_term;

#[test]
fn search_term_reads_the_pattern_of_grep_rg_git_grep_and_find_name() {
    assert_eq!(search_term(r#"grep -rn "Foo" src"#).as_deref(), Some("Foo"));
    assert_eq!(
        search_term("rg -t cs CUPrescription").as_deref(),
        Some("CUPrescription")
    );
    assert_eq!(
        search_term("git grep -n 'M02F00720'").as_deref(),
        Some("M02F00720")
    );
    assert_eq!(
        search_term("find . -name '*Prescription*.cs'").as_deref(),
        Some("Prescription")
    );
    assert_eq!(search_term("cat x | grep Foo").as_deref(), Some("Foo"));
    assert_eq!(
        search_term("grep -e Barista -n src/a.cs").as_deref(),
        Some("Barista")
    );
    assert_eq!(
        search_term("grep -A 3 -i Handler src").as_deref(),
        Some("Handler")
    );
    assert_eq!(search_term("ls -la"), None);
    assert_eq!(search_term("echo grep"), None);
}

#[test]
fn a_regex_pattern_yields_its_longest_literal_part() {
    assert_eq!(
        search_term(r"grep -E 'get(User|Role)ByIdentity\(' src").as_deref(),
        Some("ByIdentity")
    );
    assert_eq!(
        search_term(r"rg 'class\s+CUPrescription\b'").as_deref(),
        Some("CUPrescription")
    );
    assert_eq!(search_term("grep '^[a-z]+$' x"), None);
    assert_eq!(search_term("grep 'ab' x"), None);
    assert_eq!(search_term(r"grep -rn '\d+' ."), None);
}
