//! Port of tests/server-text.test.ts
use ctxhub_core::text::{fold_text, fts_terms, split_identifier};

#[test]
fn split_identifier_add_prescription_splits_at_the_capital() {
    assert_eq!(split_identifier("AddPrescription"), ["add", "prescription"]);
}
#[test]
fn split_identifier_a_feature_code_stays_whole_before_the_suffix() {
    assert_eq!(
        split_identifier("M02F00720Controller"),
        ["m02f00720", "controller"]
    );
}
#[test]
fn split_identifier_an_acronym_stays_whole_before_the_next_word() {
    assert_eq!(split_identifier("CUPrescription"), ["cu", "prescription"]);
}
#[test]
fn split_identifier_underscores_and_hyphens_separate_words() {
    assert_eq!(split_identifier("get_all-orders"), ["get", "all", "orders"]);
}
#[test]
fn fold_text_with_and_without_diacritics_folds_to_the_same_string_d_included() {
    assert_eq!(fold_text("Chỉ định thuốc, Đơn"), "chi dinh thuoc, don");
    assert_eq!(
        fold_text("Chỉ định thuốc, Đơn"),
        fold_text("chi dinh thuoc, don")
    );
}
#[test]
fn fts_terms_a_query_of_punctuation_only_gives_none() {
    assert_eq!(fts_terms(" \"*:()[] -- "), None);
    assert_eq!(fts_terms(""), None);
}
#[test]
fn fts_terms_each_word_is_folded_quoted_and_joined_by_or() {
    assert_eq!(
        fts_terms("Chỉ định").as_deref(),
        Some("\"chi\" OR \"dinh\"")
    );
}
