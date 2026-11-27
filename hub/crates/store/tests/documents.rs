//! Port of tests/server-documents.test.ts (the extractText cases; ingestDocument and ingestSessionNote need the index crate's chunker and live in the server crate).
use ctxhub_store::auth::HttpError;
use ctxhub_store::documents::{extract, extract_text, Reason};

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(format!("{}/../../../tests/fixtures/docs/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

const SENTENCE: &str = "Chỉ định thuốc M02F00720 cần cảnh báo tương tác";

fn http(e: anyhow::Error) -> (u16, String) {
    let h = e.downcast_ref::<HttpError>().expect("HttpError");
    (h.status, h.message.clone())
}

#[test]
fn md_and_txt_are_utf8() {
    assert!(extract("spec.md", &fixture("spec.md")).unwrap().text.contains(SENTENCE));
    assert_eq!(extract("a.txt", "xin chào".as_bytes()).unwrap().text, "xin chào");
}

#[test]
fn docx_via_zip_and_xml() {
    let text = extract("spec.docx", &fixture("spec.docx")).unwrap().text;
    assert!(text.contains(SENTENCE), "{text:?}");
}

#[test]
fn pdf_with_text() {
    let r = extract("spec.pdf", &fixture("spec.pdf")).unwrap();
    assert_eq!(r.reason, None);
    assert!(r.text.contains("M02F00720"), "{:?}", r.text);
}

#[test]
fn pdf_without_text_is_no_text() {
    assert_eq!(extract("scan.pdf", &fixture("scan.pdf")).unwrap().reason, Some(Reason::NoText));
}

#[test]
fn extension_is_case_insensitive() {
    assert!(extract("SPEC.PDF", &fixture("spec.pdf")).unwrap().text.contains("M02F00720"));
    assert!(extract("Spec.Docx", &fixture("spec.docx")).unwrap().text.contains(SENTENCE));
}

#[test]
fn other_extensions_are_unsupported() {
    assert_eq!(extract("a.xlsx", &[1, 2]).unwrap().reason, Some(Reason::Unsupported));
    assert_eq!(http(extract_text("a.xlsx", &[1, 2]).unwrap_err()), (422, "unsupported".to_string()));
}

#[test]
fn corrupt_pdf_and_docx_are_invalid_document() {
    let junk = b"not a real file";
    assert_eq!(http(extract("x.pdf", junk).unwrap_err()), (422, "invalid_document".to_string()));
    assert_eq!(http(extract("x.docx", junk).unwrap_err()), (422, "invalid_document".to_string()));
}
