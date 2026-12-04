//! Features from the code graph: clusters of linked files named by their folder, and codes found in text by the codes the
//! hub knows. No pattern is configured.
use ctxhub_core::features::{
    carried_codes, cluster_features, cluster_features_in, codes_in, codes_named, is_test_path,
    package_roots, rename_codes, slug, Clustered,
};
use ctxhub_core::format::Feature;
use std::collections::BTreeMap;

fn s(v: &[&str]) -> Vec<String> {
    v.iter().map(|x| x.to_string()).collect()
}

fn link(a: &str, b: &str, w: f64) -> (String, String, f64) {
    (a.into(), b.into(), w)
}

/// Two areas of a shop: orders and billing, each three files calling one another, one call between the areas, a shared
/// helper everyone calls, and a test of orders.
fn shop() -> (Vec<String>, Vec<(String, String, f64)>) {
    let files = s(&[
        "src/orders/order_service.ts",
        "src/orders/order_repo.ts",
        "src/orders/order_routes.ts",
        "src/billing/invoice.ts",
        "src/billing/payment.ts",
        "src/billing/billing_routes.ts",
        "src/utils/format.ts",
        "tests/orders.test.ts",
    ]);
    let mut links = vec![
        link(
            "src/orders/order_routes.ts",
            "src/orders/order_service.ts",
            3.0,
        ),
        link(
            "src/orders/order_service.ts",
            "src/orders/order_repo.ts",
            4.0,
        ),
        link(
            "src/orders/order_routes.ts",
            "src/orders/order_repo.ts",
            1.0,
        ),
        link(
            "src/billing/billing_routes.ts",
            "src/billing/invoice.ts",
            3.0,
        ),
        link("src/billing/invoice.ts", "src/billing/payment.ts", 4.0),
        link(
            "src/billing/billing_routes.ts",
            "src/billing/payment.ts",
            1.0,
        ),
        link("src/orders/order_service.ts", "src/billing/invoice.ts", 1.0),
        link("tests/orders.test.ts", "src/orders/order_service.ts", 2.0),
    ];
    for f in &files[..6] {
        links.push(link(f, "src/utils/format.ts", 1.0));
    }
    (files, links)
}

fn codes(c: &Clustered) -> Vec<&str> {
    c.features.iter().map(|f| f.code.as_str()).collect()
}

#[test]
fn linked_files_of_one_folder_become_one_feature_named_by_the_folder() {
    let (files, links) = shop();
    let c = cluster_features(&files, &links);
    assert_eq!(codes(&c), vec!["billing", "orders"], "{c:?}");
    assert_eq!(c.feature_of("src/orders/order_repo.ts"), Some("orders"));
    assert_eq!(c.feature_of("src/billing/payment.ts"), Some("billing"));
    let orders = c.features.iter().find(|f| f.code == "orders").unwrap();
    // a folder feature has no name apart from its code (round 4 F11): the code already says the folder
    assert_eq!(orders.name, None);
}

#[test]
fn a_test_file_joins_the_feature_it_calls() {
    let (files, links) = shop();
    let c = cluster_features(&files, &links);
    assert!(is_test_path("tests/orders.test.ts"));
    assert_eq!(c.feature_of("tests/orders.test.ts"), Some("orders"));
}

#[test]
fn the_same_input_in_any_order_gives_the_same_features() {
    let (files, links) = shop();
    let a = cluster_features(&files, &links);
    let mut files2 = files.clone();
    files2.reverse();
    let mut links2: Vec<_> = links
        .iter()
        .map(|(x, y, w)| (y.clone(), x.clone(), *w))
        .collect();
    links2.reverse();
    let b = cluster_features(&files2, &links2);
    assert_eq!(a, b);
}

#[test]
fn every_feature_file_maps_back_to_its_feature_and_codes_are_unique() {
    let (files, links) = shop();
    let c = cluster_features(&files, &links);
    let mut seen = std::collections::HashSet::new();
    for f in &c.features {
        assert!(seen.insert(f.code.clone()), "duplicate code {}", f.code);
        for file in &f.files {
            assert_eq!(c.feature_of(file), Some(f.code.as_str()));
        }
    }
    for (file, code) in &c.of_file {
        let f = c.features.iter().find(|f| &f.code == code).unwrap();
        assert!(f.files.contains(file));
    }
}

#[test]
fn an_unrelated_new_file_leaves_every_existing_code_alone() {
    let (mut files, links) = shop();
    let before = cluster_features(&files, &links);
    files.push("scripts/one_off.ts".into());
    let after = cluster_features(&files, &links);
    for (file, code) in &before.of_file {
        assert_eq!(after.feature_of(file), Some(code.as_str()), "{file}");
    }
}

#[test]
fn two_clusters_with_one_folder_name_get_distinct_codes() {
    // two separate `api` folders that never call each other
    let files = s(&[
        "shop/api/cart.py",
        "shop/api/checkout.py",
        "admin/api/users.py",
        "admin/api/roles.py",
    ]);
    let links = vec![
        link("shop/api/cart.py", "shop/api/checkout.py", 5.0),
        link("admin/api/users.py", "admin/api/roles.py", 5.0),
    ];
    let c = cluster_features(&files, &links);
    let got = codes(&c);
    assert_eq!(got.len(), 2, "{got:?}");
    assert_ne!(got[0], got[1]);
    assert!(got.iter().all(|c| c.starts_with("api")), "{got:?}");
}

#[test]
fn a_repo_with_no_links_still_groups_files_by_folder() {
    let files = s(&[
        "lib/geo/point.rb",
        "lib/geo/line.rb",
        "lib/money/amount.rb",
        "lib/money/currency.rb",
    ]);
    let c = cluster_features(&files, &[]);
    assert_eq!(codes(&c), vec!["geo", "money"], "{c:?}");
}

#[test]
fn nothing_to_cluster_gives_no_features() {
    assert_eq!(cluster_features(&[], &[]), Clustered::default());
}

#[test]
fn codes_in_finds_known_codes_as_whole_words_in_order() {
    let vocab = words(&["orders", "store-queries", "M02F00720"]);
    assert_eq!(
        codes_in(
            "fix m02f00720 then Store-Queries; M02F007201 is not one",
            &vocab
        ),
        vec!["M02F00720", "store-queries"]
    );
}

#[test]
fn a_one_word_code_counts_only_when_marked() {
    let vocab = words(&["orders"]);
    assert!(codes_in("the orders page is slow", &vocab).is_empty());
    assert_eq!(codes_in("the `orders` feature", &vocab), vec!["orders"]);
    assert_eq!(codes_in("see feature:orders", &vocab), vec!["orders"]);
}

#[test]
fn codes_in_with_no_vocab_finds_nothing() {
    assert!(codes_in("M02F00720", &[]).is_empty());
}

/// Each code names itself.
fn words(codes: &[&str]) -> Vec<(String, String)> {
    codes
        .iter()
        .map(|c| (c.to_string(), c.to_string()))
        .collect()
}

#[test]
fn a_name_in_the_vocab_gives_its_feature_code() {
    let vocab = vec![
        ("TK-12".to_string(), "kho-tk-12".to_string()),
        ("kho-tk-12".to_string(), "kho-tk-12".to_string()),
    ];
    assert_eq!(
        codes_in("lập phiếu tk-12 rồi sửa kho-tk-12", &vocab),
        vec!["kho-tk-12"]
    );
}

#[test]
fn files_that_share_a_code_like_name_take_it_as_their_code() {
    // the same rule for every repo: the name most files of the cluster share, when it reads as a code
    let files = s(&[
        "api/Controllers/M02/M02F00720Controller.cs",
        "api/Commands/M02/M02F00720Commands.cs",
        "web/src/orders/OrderList.tsx",
        "web/src/orders/OrderForm.tsx",
    ]);
    let links = vec![
        (files[0].clone(), files[1].clone(), 3.0),
        (files[2].clone(), files[3].clone(), 3.0),
    ];
    let codes: Vec<String> = cluster_features(&files, &links)
        .features
        .into_iter()
        .map(|f| f.code)
        .collect();
    assert_eq!(codes, vec!["M02F00720", "orders"]);
}

#[test]
fn a_shared_name_without_a_letter_is_not_a_code() {
    // dated migrations share `2026_11_27_1`: the folder names them
    let files = s(&[
        "api/migrations/versions/2026_11_27_1_layers.py",
        "api/migrations/versions/2026_11_27_1_assets.py",
    ]);
    let links = vec![(files[0].clone(), files[1].clone(), 3.0)];
    let codes: Vec<String> = cluster_features(&files, &links)
        .features
        .into_iter()
        .map(|f| f.code)
        .collect();
    assert_eq!(codes, vec!["versions"]);
}

fn feature(code: &str, files: &[&str]) -> Feature {
    Feature {
        code: code.into(),
        module: String::new(),
        name: None,
        files: s(files),
    }
}

fn before(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(f, c)| (f.to_string(), c.to_string()))
        .collect()
}

#[test]
fn a_new_cluster_keeps_the_code_of_the_old_feature_it_mostly_is() {
    let previous = before(&[
        ("a/x.rs", "core"),
        ("a/y.rs", "core"),
        ("a/z.rs", "core"),
        ("b/q.rs", "server-api"),
    ]);
    // the clustering now calls the same files `index` and the server part `server`
    let now = [
        feature("index", &["a/x.rs", "a/y.rs", "a/w.rs"]),
        feature("server", &["b/q.rs", "b/r.rs"]),
    ];
    let renamed = carried_codes(&now, &previous);
    assert_eq!(renamed.get("index").map(String::as_str), Some("core"));
    assert_eq!(
        renamed.get("server").map(String::as_str),
        Some("server-api")
    );
}

#[test]
fn a_code_that_still_exists_stays_and_an_old_code_goes_to_one_cluster_only() {
    let previous = before(&[
        ("a/x.rs", "core"),
        ("a/y.rs", "core"),
        ("a/z.rs", "core"),
        ("a/v.rs", "core"),
    ]);
    // `core` still exists; `parts` took two of its files but the code is not moved off a feature that has it
    let now = [
        feature("core", &["a/x.rs", "a/y.rs"]),
        feature("parts", &["a/z.rs", "a/v.rs"]),
    ];
    assert!(carried_codes(&now, &previous).is_empty());
    // a cluster split in two: the larger half keeps the code, the other keeps its new code
    let now = [
        feature("one", &["a/x.rs", "a/y.rs", "a/z.rs"]),
        feature("two", &["a/v.rs", "n/new.rs"]),
    ];
    let renamed = carried_codes(&now, &previous);
    assert_eq!(renamed.get("one").map(String::as_str), Some("core"));
    assert!(!renamed.contains_key("two"));
}

#[test]
fn a_new_code_equal_to_a_kept_one_gets_a_number() {
    let previous = before(&[("a/x.rs", "store"), ("a/y.rs", "store")]);
    let now = [
        feature("queries", &["a/x.rs", "a/y.rs"]),
        feature("store", &["s/p.rs", "s/q.rs"]),
    ];
    let renamed = carried_codes(&now, &previous);
    assert_eq!(renamed.get("queries").map(String::as_str), Some("store"));
    assert_eq!(renamed.get("store").map(String::as_str), Some("store-2"));
}

#[test]
fn renaming_reaches_every_record_of_the_index() {
    let mut index: ctxhub_core::format::IndexJson = serde_json::from_value(serde_json::json!({
        "engine_version": "1.0.0", "repo": "r", "branch": "main", "commit": "c", "indexed_at": "t",
        "features": [{"code": "index", "module": "", "files": ["a.rs"]}],
        "symbols": [], "endpoints": [], "handlers": [], "services": [], "entities": [], "migrations": [],
        "reports": [], "tests": [], "commits": [{"hash": "s", "author": "a", "date": "d", "message": "m", "files": ["a.rs"], "features": ["index"]}],
        "docs": [], "warnings": [], "calls": []
    }))
    .unwrap();
    rename_codes(
        &mut index,
        &BTreeMap::from([("index".to_string(), "core".to_string())]),
    );
    assert_eq!(index.features[0].code, "core");
    assert_eq!(index.commits[0].features, ["core"]);
}

#[test]
fn a_plain_word_names_a_known_code_in_a_note_but_not_in_a_document() {
    let vocab = words(&["queries", "core", "M02F00720"]);
    assert_eq!(
        codes_named("đang sửa core, phần queries chậm", &vocab),
        ["core", "queries"]
    );
    assert!(codes_in("đang sửa core, phần queries chậm", &vocab).is_empty());
    // a short word is too likely to be an ordinary word
    assert!(codes_named("the api is down", &words(&["api"])).is_empty());
}

#[test]
fn folder_names_with_diacritics_or_other_scripts_give_readable_codes() {
    assert_eq!(slug("đơn-thuốc"), "don-thuoc");
    assert_eq!(slug("kê đơn"), "ke-don");
    assert_eq!(slug("注文"), "注文");
}

#[test]
fn a_number_in_file_names_is_not_cut_into_a_name_and_a_technical_name_alone_is_no_feature() {
    // mod10..mod19 share `mod1`, which is no name: the folder names the cluster
    let files: Vec<String> = (10..20)
        .map(|n| format!("src/inventory/mod{n}.ts"))
        .collect();
    let links: Vec<(String, String, f64)> =
        files.windows(2).map(|w| link(&w[0], &w[1], 2.0)).collect();
    let c = cluster_features(&files, &links);
    assert_eq!(codes(&c), ["inventory"]);
    // a lone file named like a standard is not a work item; one named by a work code is
    let files = s(&[
        "src/time/ISO8601Parser.ts",
        "src/iam/IAMF40030Controller.ts",
    ]);
    let c = cluster_features(&files, &[]);
    assert_eq!(codes(&c), ["IAMF40030"]);
}

#[test]
fn net_and_io_name_an_area_outside_a_java_package_path() {
    let files = s(&["src/net/socket.ts", "src/net/retry.ts", "src/net/pool.ts"]);
    let links = vec![
        link(&files[0], &files[1], 2.0),
        link(&files[1], &files[2], 2.0),
    ];
    assert_eq!(codes(&cluster_features(&files, &links)), ["net"]);
    let files = s(&[
        "src/main/java/net/acme/billing/Invoice.java",
        "src/main/java/net/acme/billing/Payment.java",
    ]);
    let links = vec![link(&files[0], &files[1], 2.0)];
    assert_eq!(codes(&cluster_features(&files, &links)), ["billing"]);
}

#[test]
fn tests_are_placed_by_the_source_features_not_by_a_shared_test_helper() {
    let files = s(&[
        "crates/a/src/alpha.rs",
        "crates/a/src/alpha_more.rs",
        "crates/a/src/beta.rs",
        "crates/a/src/beta_more.rs",
        "crates/a/tests/common/mod.rs",
        "crates/a/tests/x_alpha.rs",
        "crates/a/tests/x_beta.rs",
    ]);
    let links = vec![
        link("crates/a/src/alpha.rs", "crates/a/src/alpha_more.rs", 6.0),
        link("crates/a/src/beta.rs", "crates/a/src/beta_more.rs", 6.0),
        // the helper calls alpha a lot; every test calls the helper
        link("crates/a/tests/common/mod.rs", "crates/a/src/alpha.rs", 9.0),
        link(
            "crates/a/tests/x_alpha.rs",
            "crates/a/tests/common/mod.rs",
            9.0,
        ),
        link(
            "crates/a/tests/x_beta.rs",
            "crates/a/tests/common/mod.rs",
            9.0,
        ),
        link("crates/a/tests/x_alpha.rs", "crates/a/src/alpha.rs", 1.0),
        link("crates/a/tests/x_beta.rs", "crates/a/src/beta.rs", 1.0),
    ];
    let c = cluster_features(&files, &links);
    let of = |f: &str| c.of_file.get(f).cloned().unwrap_or_default();
    assert_ne!(
        of("crates/a/tests/x_beta.rs"),
        of("crates/a/tests/x_alpha.rs"),
        "{:?}",
        c.of_file
    );
    assert_eq!(of("crates/a/tests/x_beta.rs"), of("crates/a/src/beta.rs"));
}

#[test]
fn a_file_stays_in_its_old_feature_unless_its_links_now_clearly_point_elsewhere() {
    let previous = before(&[
        ("a/x.rs", "core"),
        ("a/y.rs", "core"),
        ("b/p.rs", "store"),
        ("b/q.rs", "store"),
    ]);
    // the new run put y.rs in store; its links to core and store weigh the same: it goes back
    let now = [
        feature("core", &["a/x.rs"]),
        feature("store", &["a/y.rs", "b/p.rs", "b/q.rs"]),
    ];
    let links = vec![link("a/y.rs", "a/x.rs", 2.0), link("a/y.rs", "b/p.rs", 2.0)];
    let back = carried_back(&now, &previous, &links);
    assert_eq!(
        back,
        BTreeMap::from([("a/y.rs".to_string(), "core".to_string())])
    );
    // most of its links now go to store: it moves
    let links = vec![link("a/y.rs", "a/x.rs", 1.0), link("a/y.rs", "b/p.rs", 4.0)];
    assert!(carried_back(&now, &previous, &links).is_empty());
}

fn carried_back(
    now: &[Feature],
    previous: &BTreeMap<String, String>,
    links: &[(String, String, f64)],
) -> BTreeMap<String, String> {
    ctxhub_core::features::sticky_files(now, previous, links)
}

#[test]
fn moving_a_file_updates_the_feature_lists_and_its_records() {
    let mut index: ctxhub_core::format::IndexJson = serde_json::from_value(serde_json::json!({
        "engine_version": "1.0.0", "repo": "r", "branch": "main", "commit": "c", "indexed_at": "t",
        "features": [{"code": "core", "module": "m1", "files": ["a.rs"]}, {"code": "store", "module": "m2", "files": ["b.rs", "y.rs"]}],
        "symbols": [], "endpoints": [], "handlers": [], "services": [], "entities": [], "migrations": [],
        "reports": [], "tests": [], "commits": [{"hash": "s", "author": "a", "date": "d", "message": "m", "files": ["y.rs"], "features": ["store"]}],
        "docs": [], "warnings": [], "calls": []
    }))
    .unwrap();
    ctxhub_core::features::move_files(
        &mut index,
        &BTreeMap::from([("y.rs".to_string(), "core".to_string())]),
    );
    assert_eq!(index.features[0].files, ["a.rs", "y.rs"]);
    assert_eq!(index.features[1].files, ["b.rs"]);
    assert_eq!(index.commits[0].features, ["core"]);
}

#[test]
fn two_clusters_of_one_folder_are_told_apart_by_a_sub_folder_before_a_file_name() {
    let files = s(&[
        "plugin/src/x1.rs",
        "plugin/src/x2.rs",
        "plugin/src/x3.rs",
        "plugin/src/y1.rs",
        "plugin/src/y2.rs",
        "plugin/src/tools/t1.rs",
    ]);
    let links = vec![
        link("plugin/src/x1.rs", "plugin/src/x2.rs", 10.0),
        link("plugin/src/x2.rs", "plugin/src/x3.rs", 10.0),
        link("plugin/src/x1.rs", "plugin/src/x3.rs", 10.0),
        link("plugin/src/y1.rs", "plugin/src/y2.rs", 10.0),
        link("plugin/src/y2.rs", "plugin/src/tools/t1.rs", 10.0),
        link("plugin/src/y1.rs", "plugin/src/tools/t1.rs", 10.0),
    ];
    let c = cluster_features(&files, &links);
    assert_eq!(codes(&c), ["plugin-tools", "plugin-x1"], "{:?}", c.features);
}

#[test]
fn a_feature_never_spans_two_packages() {
    let files = s(&[
        "crates/core/src/a.rs",
        "crates/core/src/b.rs",
        "crates/store/src/c.rs",
        "crates/store/src/d.rs",
    ]);
    let links = vec![
        link("crates/core/src/a.rs", "crates/store/src/c.rs", 20.0),
        link("crates/core/src/b.rs", "crates/store/src/d.rs", 20.0),
        link("crates/core/src/a.rs", "crates/core/src/b.rs", 5.0),
        link("crates/store/src/c.rs", "crates/store/src/d.rs", 5.0),
    ];
    // without package roots the strong cross links make one feature
    assert_eq!(cluster_features(&files, &links).features.len(), 1);
    let roots = package_roots(&s(&[
        "Cargo.toml",
        "crates/core/Cargo.toml",
        "crates/store/Cargo.toml",
        "README.md",
    ]));
    assert_eq!(roots, ["", "crates/core", "crates/store"]);
    let c = cluster_features_in(&files, &links, &roots);
    assert_eq!(codes(&c), ["core", "store"], "{:?}", c.features);
}

#[test]
fn a_folder_of_a_small_tree_does_not_take_a_word_the_main_code_names_files_by() {
    let files = s(&[
        "scripts/probe/sandbox/echo.ts",
        "scripts/probe/sandbox/run.ts",
        "app/src/tools/sandbox_policy.rs",
        "app/src/tools/sandbox_run.rs",
        "app/src/tools/output.rs",
    ]);
    let links = vec![
        link(
            "scripts/probe/sandbox/echo.ts",
            "scripts/probe/sandbox/run.ts",
            5.0,
        ),
        link(
            "app/src/tools/sandbox_policy.rs",
            "app/src/tools/sandbox_run.rs",
            5.0,
        ),
        link(
            "app/src/tools/sandbox_run.rs",
            "app/src/tools/output.rs",
            5.0,
        ),
    ];
    let c = cluster_features(&files, &links);
    assert_eq!(codes(&c), ["probe-sandbox", "tools"], "{:?}", c.features);
}

#[test]
fn a_code_that_names_a_folder_does_not_go_on_to_files_outside_it() {
    // `core` held files of `core/` and `store/`; the new cluster holds only the `store/` files
    let previous = before(&[
        ("core/src/a.rs", "core"),
        ("core/src/b.rs", "core"),
        ("store/src/c.rs", "core"),
        ("store/src/d.rs", "core"),
        ("store/src/e.rs", "core"),
    ]);
    let now = [
        feature(
            "store-scope",
            &["store/src/c.rs", "store/src/d.rs", "store/src/e.rs"],
        ),
        feature("core-docs", &["core/src/a.rs", "core/src/b.rs"]),
    ];
    let renamed = carried_codes(&now, &previous);
    assert_eq!(renamed.get("store-scope"), None, "{renamed:?}");
    assert_eq!(
        renamed.get("core-docs").map(String::as_str),
        Some("core"),
        "{renamed:?}"
    );
}

#[test]
fn a_lone_file_of_a_package_without_a_feature_joins_no_other_package() {
    let files = s(&["app/src/main.rs", "store/src/a.rs", "store/src/b.rs"]);
    let links = vec![
        link("app/src/main.rs", "store/src/a.rs", 20.0),
        link("store/src/a.rs", "store/src/b.rs", 5.0),
    ];
    let roots = package_roots(&s(&["app/Cargo.toml", "store/Cargo.toml"]));
    let c = cluster_features_in(&files, &links, &roots);
    assert_eq!(c.feature_of("app/src/main.rs"), None, "{:?}", c.features);
    assert_eq!(c.feature_of("store/src/a.rs"), Some("store"));
}

#[test]
fn a_flat_repo_of_numbered_files_is_not_named_by_a_cut_number() {
    let files = s(&["mod10.ts", "mod11.ts", "mod12.ts", "mod13.ts"]);
    let links = vec![
        link("mod10.ts", "mod11.ts", 5.0),
        link("mod11.ts", "mod12.ts", 5.0),
        link("mod12.ts", "mod13.ts", 5.0),
    ];
    let c = cluster_features(&files, &links);
    assert_eq!(codes(&c), ["mod"], "{:?}", c.features);
}

fn codes_of(files: &[&str], links: &[(String, String, f64)]) -> Vec<String> {
    cluster_features(&s(files), links)
        .features
        .into_iter()
        .map(|f| f.code)
        .collect()
}

#[test]
fn a_numbered_series_of_files_is_named_by_its_folder_not_by_the_words_before_the_number() {
    let files = [
        "src/billing/billing_part0.py",
        "src/billing/billing_part1.py",
        "src/billing/billing_part2.py",
    ];
    let links = vec![link(files[0], files[1], 1.0), link(files[1], files[2], 1.0)];
    assert_eq!(codes_of(&files, &links), ["billing"]);
}

#[test]
fn a_work_code_names_a_flat_cluster_beside_a_technical_name() {
    let files = ["lib/ISO8601.py", "lib/TK12A_report.py"];
    let links = vec![link(files[0], files[1], 2.0)];
    assert_eq!(codes_of(&files, &links), ["tk12a"]);
}

#[test]
fn a_generic_folder_names_its_files_not_its_first_file() {
    let files = [
        "src/utils/alpha.ts",
        "src/utils/beta.ts",
        "src/utils/gamma.ts",
        "src/utils/delta.ts",
    ];
    assert_eq!(codes_of(&files, &[]), ["utils"]);
}

#[test]
fn a_new_file_at_the_edge_of_a_cluster_does_not_rename_it() {
    // two clusters in `src/store`, no sub-folder and no shared word: the one of `db.rs` is named by its most linked file
    let files = s(&[
        "src/store/db.rs",
        "src/store/users.rs",
        "src/store/tokens.rs",
        "src/store/summary.rs",
        "src/store/report.rs",
    ]);
    let mut links = vec![
        link("src/store/users.rs", "src/store/db.rs", 5.0),
        link("src/store/tokens.rs", "src/store/db.rs", 5.0),
        link("src/store/users.rs", "src/store/tokens.rs", 2.0),
        link("src/store/summary.rs", "src/store/report.rs", 5.0),
    ];
    let before = cluster_features(&files, &links);
    let mut files = files;
    files.push("src/store/aaa_audit.rs".into());
    links.push(link("src/store/aaa_audit.rs", "src/store/tokens.rs", 1.0));
    let after = cluster_features(&files, &links);
    assert_eq!(
        after.feature_of("src/store/aaa_audit.rs"),
        after.feature_of("src/store/db.rs"),
        "{after:?}"
    );
    for (file, code) in &before.of_file {
        assert_eq!(
            after.feature_of(file),
            Some(code.as_str()),
            "{file}: {after:?}"
        );
    }
    assert!(
        !codes(&after).iter().any(|c| c.contains("aaa")),
        "{:?}",
        codes(&after)
    );
}

#[test]
fn a_test_of_a_package_with_no_feature_does_not_join_a_feature_of_the_package_it_calls() {
    // `crates/cli` is a binary crate of one file, so no feature; its tests call into `crates/tools`
    let files = s(&[
        "crates/tools/src/a.rs",
        "crates/tools/src/b.rs",
        "crates/cli/src/main.rs",
        "crates/cli/tests/run.rs",
    ]);
    let links = vec![
        link("crates/tools/src/a.rs", "crates/tools/src/b.rs", 5.0),
        link("crates/cli/tests/run.rs", "crates/tools/src/a.rs", 10.0),
        link("crates/cli/src/main.rs", "crates/tools/src/a.rs", 3.0),
    ];
    let roots = package_roots(&s(&[
        "Cargo.toml",
        "crates/tools/Cargo.toml",
        "crates/cli/Cargo.toml",
    ]));
    let c = cluster_features_in(&files, &links, &roots);
    assert_eq!(c.feature_of("crates/cli/tests/run.rs"), None, "{c:?}");
    assert!(c.feature_of("crates/tools/src/a.rs").is_some(), "{c:?}");
}

#[test]
fn root_package_tests_with_no_link_into_its_feature_and_fixture_trees_join_no_feature() {
    // the root `package.json` package has one feature (`bench`); `hub/` is a Rust package of its own
    let files = s(&[
        "bench/compare.ts",
        "bench/collect.ts",
        "bench/report.ts",
        "hub/src/a.rs",
        "hub/src/b.rs",
        "tests/bench-collect.test.ts",
        "tests/plugin-hook.test.ts",
        "tests/fixtures/langs/c/sample.c",
        "tests/fixtures/langs/java/ItemController.java",
    ]);
    let links = vec![
        link("bench/compare.ts", "bench/collect.ts", 3.0),
        link("bench/collect.ts", "bench/report.ts", 3.0),
        link("hub/src/a.rs", "hub/src/b.rs", 5.0),
        link("tests/bench-collect.test.ts", "bench/collect.ts", 4.0),
        link(
            "tests/fixtures/langs/java/ItemController.java",
            "bench/report.ts",
            1.0,
        ),
    ];
    let roots = package_roots(&s(&["package.json", "hub/Cargo.toml"]));
    let c = cluster_features_in(&files, &links, &roots);
    let bench = c
        .feature_of("bench/collect.ts")
        .expect("bench is a feature");
    assert_eq!(
        c.feature_of("tests/bench-collect.test.ts"),
        Some(bench),
        "{c:?}"
    );
    assert_eq!(c.feature_of("tests/plugin-hook.test.ts"), None, "{c:?}");
    assert_eq!(
        c.feature_of("tests/fixtures/langs/c/sample.c"),
        None,
        "{c:?}"
    );
    assert_eq!(
        c.feature_of("tests/fixtures/langs/java/ItemController.java"),
        None,
        "{c:?}"
    );
}
