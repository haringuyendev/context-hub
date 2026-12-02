//! Features from the code graph: clusters of linked files named by their folder, and codes found in text by the codes the
//! hub knows. No pattern is configured.
use ctxhub_core::features::{cluster_features, codes_in, is_test_path, Clustered};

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
        link("src/orders/order_routes.ts", "src/orders/order_service.ts", 3.0),
        link("src/orders/order_service.ts", "src/orders/order_repo.ts", 4.0),
        link("src/orders/order_routes.ts", "src/orders/order_repo.ts", 1.0),
        link("src/billing/billing_routes.ts", "src/billing/invoice.ts", 3.0),
        link("src/billing/invoice.ts", "src/billing/payment.ts", 4.0),
        link("src/billing/billing_routes.ts", "src/billing/payment.ts", 1.0),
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
    assert_eq!(orders.name.as_deref(), Some("orders"));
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
    let mut links2: Vec<_> = links.iter().map(|(x, y, w)| (y.clone(), x.clone(), *w)).collect();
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
    let files = s(&["lib/geo/point.rb", "lib/geo/line.rb", "lib/money/amount.rb", "lib/money/currency.rb"]);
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
        codes_in("fix m02f00720 then Store-Queries; M02F007201 is not one", &vocab),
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
    codes.iter().map(|c| (c.to_string(), c.to_string())).collect()
}

#[test]
fn a_name_in_the_vocab_gives_its_feature_code() {
    let vocab = vec![
        ("TK-12".to_string(), "kho-tk-12".to_string()),
        ("kho-tk-12".to_string(), "kho-tk-12".to_string()),
    ];
    assert_eq!(codes_in("lập phiếu tk-12 rồi sửa kho-tk-12", &vocab), vec!["kho-tk-12"]);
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
    let codes: Vec<String> = cluster_features(&files, &links).features.into_iter().map(|f| f.code).collect();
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
    let codes: Vec<String> = cluster_features(&files, &links).features.into_iter().map(|f| f.code).collect();
    assert_eq!(codes, vec!["versions"]);
}
