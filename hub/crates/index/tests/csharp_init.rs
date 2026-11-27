//! Port of tests/engine-csharp-init.test.ts
use ctxhub_index::csharp::parse_csharp;

// The TS parser needed an async initParser(); the native grammar needs none, so the equivalent
// guarantee is that the first call on a fresh process parses without any setup.
#[test]
fn parse_csharp_needs_no_init_call() {
    let f = parse_csharp("A.cs", "class A {}");
    assert!(f.warning.is_none());
    assert_eq!(f.symbols.len(), 1);
}
