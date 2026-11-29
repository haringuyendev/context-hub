//! Task 24 fix round 1 (no TS file): redirect targets are resolved with WHATWG rules, so a path that merely contains "://" stays relative.
use ctxhub_plugin::tools::fetch::{is_blocked_address, resolve_location};

#[test]
fn a_path_with_a_url_in_its_query_is_relative_not_absolute() {
    assert_eq!(
        resolve_location("http://h.example/a/b", "/next?u=https://x").as_deref(),
        Some("http://h.example/next?u=https://x")
    );
    assert_eq!(
        resolve_location("http://h.example/a/b", "c?u=https://x").as_deref(),
        Some("http://h.example/a/c?u=https://x")
    );
}

#[test]
fn relative_scheme_relative_and_absolute_locations() {
    let base = "https://h.example/a/b/page?q=1";
    assert_eq!(
        resolve_location(base, "../c").as_deref(),
        Some("https://h.example/a/c")
    );
    assert_eq!(
        resolve_location(base, "./d").as_deref(),
        Some("https://h.example/a/b/d")
    );
    assert_eq!(
        resolve_location(base, "?z=2").as_deref(),
        Some("https://h.example/a/b/page?z=2")
    );
    assert_eq!(
        resolve_location(base, "//o.example/x").as_deref(),
        Some("https://o.example/x")
    );
    assert_eq!(
        resolve_location(base, "http://abs.example/y").as_deref(),
        Some("http://abs.example/y")
    );
}

#[test]
fn internal_addresses_stay_blocked() {
    for ip in [
        "127.0.0.1",
        "10.0.0.1",
        "169.254.169.254",
        "::1",
        "fe80::1",
        "::ffff:127.0.0.1",
        "not an ip",
    ] {
        assert!(is_blocked_address(ip), "{ip}");
    }
    assert!(!is_blocked_address("93.184.216.34"));
}
