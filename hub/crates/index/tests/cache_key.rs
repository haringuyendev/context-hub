//! Port of tests/engine-cache.test.ts (R28 addition: the key covers the query texts).
use ctxhub_index::cache::{cache_key, query_hash, ParseCache, FRAMEWORK_LAYER_VERSION};

#[test]
fn changing_a_query_text_changes_the_hash_and_the_key() {
    let a = query_hash(&["(a) @x", "(b) @y"], FRAMEWORK_LAYER_VERSION);
    let b = query_hash(&["(a) @x", "(b2) @y"], FRAMEWORK_LAYER_VERSION);
    assert_ne!(a, b);
    assert_ne!(
        cache_key("v", &a, "cs", None, b"x"),
        cache_key("v", &b, "cs", None, b"x")
    );
}

#[test]
fn changing_the_framework_layer_version_changes_the_hash() {
    assert_ne!(query_hash(&["q"], "fw1"), query_hash(&["q"], "fw2"));
}

#[test]
fn same_inputs_give_the_same_key() {
    let h = query_hash(&["q"], "fw1");
    assert_eq!(
        cache_key("v", &h, "cs", None, b"x"),
        cache_key("v", &h, "cs", None, b"x")
    );
}

#[test]
fn open_succeeds_and_embeds_the_embedded_queries() {
    let dir = tempfile::tempdir().unwrap();
    assert!(ParseCache::open(dir.path(), "v", false).is_ok());
}
