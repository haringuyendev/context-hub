//! Port of tests/server-documents.test.ts: extractText, ingestDocument and ingestSessionNote.
use ctxhub_store::auth::HttpError;
mod common;

use common::{count, enroll_his, http_error, know_feature, new_user, store_with_projects, strings};
use ctxhub_store::auth::{Role, User};
use ctxhub_store::documents::{extract, extract_text, Reason};
use ctxhub_store::submit::{
    ingest_document, ingest_session_note, DocumentSubmission, SessionNoteSubmission,
};
use ctxhub_store::Store;

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(format!(
        "{}/../../../tests/fixtures/docs/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

const SENTENCE: &str = "Chỉ định thuốc M02F00720 cần cảnh báo tương tác";

fn http(e: anyhow::Error) -> (u16, String) {
    let h = e.downcast_ref::<HttpError>().expect("HttpError");
    (h.status, h.message.clone())
}

#[test]
fn md_and_txt_are_utf8() {
    assert!(extract("spec.md", &fixture("spec.md"))
        .unwrap()
        .text
        .contains(SENTENCE));
    assert_eq!(
        extract("a.txt", "xin chào".as_bytes()).unwrap().text,
        "xin chào"
    );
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
    assert_eq!(
        extract("scan.pdf", &fixture("scan.pdf")).unwrap().reason,
        Some(Reason::NoText)
    );
}

#[test]
fn extension_is_case_insensitive() {
    assert!(extract("SPEC.PDF", &fixture("spec.pdf"))
        .unwrap()
        .text
        .contains("M02F00720"));
    assert!(extract("Spec.Docx", &fixture("spec.docx"))
        .unwrap()
        .text
        .contains(SENTENCE));
}

#[test]
fn other_extensions_are_unsupported() {
    assert_eq!(
        extract("a.xlsx", &[1, 2]).unwrap().reason,
        Some(Reason::Unsupported)
    );
    assert_eq!(
        http(extract_text("a.xlsx", &[1, 2]).unwrap_err()),
        (422, "unsupported".to_string())
    );
}

#[test]
fn corrupt_pdf_and_docx_are_invalid_document() {
    let junk = b"not a real file";
    assert_eq!(
        http(extract("x.pdf", junk).unwrap_err()),
        (422, "invalid_document".to_string())
    );
    assert_eq!(
        http(extract("x.docx", junk).unwrap_err()),
        (422, "invalid_document".to_string())
    );
}

fn hub() -> (Store, tempfile::TempDir, User) {
    let s = store_with_projects(&[(1, "his")]);
    let u = new_user(&s, "ba", Role::Ba);
    (s, tempfile::tempdir().unwrap(), u)
}

fn doc(
    s: &Store,
    dir: &std::path::Path,
    u: &User,
    filename: &str,
    bytes: &[u8],
    note: Option<&str>,
    project: &str,
) -> anyhow::Result<ctxhub_store::submit::DocumentResult> {
    ingest_document(
        s,
        dir,
        &DocumentSubmission {
            user_id: u.id,
            project,
            filename,
            bytes,
            note,
        },
    )
}

fn note(
    s: &Store,
    dir: &std::path::Path,
    u: &User,
    text: &str,
    project: &str,
) -> anyhow::Result<i64> {
    ingest_session_note(
        s,
        dir,
        &SessionNoteSubmission {
            user_id: u.id,
            project,
            repo: "his-server",
            branch: "main",
            commit: "abc123",
            text,
        },
    )
}

fn expect_nothing_stored(s: &Store, dir: &std::path::Path) {
    assert_eq!(count(s, "SELECT count(*) FROM submissions"), 0);
    assert_eq!(count(s, "SELECT count(*) FROM chunk"), 0);
    assert!(!dir.join("submissions").exists());
}

#[test]
fn md_becomes_chunks_with_origin_document_and_a_stored_payload() {
    let (s, dir, u) = hub();
    enroll_his(&s, &new_user(&s, "dev", Role::Dev), "his", "his-server");
    know_feature(&s, "his", "his-server", "M02F00720"); // an index of the repo has this feature
    let bytes = fixture("spec.md");
    let r = doc(
        &s,
        dir.path(),
        &u,
        "spec.md",
        &bytes,
        Some("bản nháp"),
        "his",
    )
    .unwrap();
    assert!(r.chunks >= 1);
    assert_eq!(r.reason, None);
    let (kind, submitter, meta, payload): (String, i64, String, String) = s
        .read(|c| {
            Ok(c.query_row(
                "SELECT kind, submitter_id, meta_json, payload_path FROM submissions WHERE id = ?1",
                [r.id],
                |x| Ok((x.get(0)?, x.get(1)?, x.get(2)?, x.get(3)?)),
            )?)
        })
        .unwrap();
    assert_eq!((kind.as_str(), submitter), ("document", u.id));
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&meta).unwrap(),
        serde_json::json!({ "filename": "spec.md", "bytes": bytes.len(), "note": "bản nháp" })
    );
    let rows = strings(&s, &format!("SELECT origin || '|' || file || '|' || features || '|' || submission_id FROM chunk WHERE submission_id = {}", r.id));
    assert_eq!(rows.len(), r.chunks);
    assert!(rows
        .iter()
        .all(|c| c.starts_with("document|spec.md|") && c.ends_with(&format!("|{}", r.id))));
    assert!(rows.iter().any(|c| c.contains("M02F00720")));
    assert_eq!(
        std::fs::read(dir.path().join(payload).join("spec.md")).unwrap(),
        bytes
    );
    assert_eq!(strings(&s, "SELECT rsk FROM chunk LIMIT 1"), ["1||"]);
}

#[test]
fn meta_omits_note_when_none_given() {
    let (s, dir, u) = hub();
    let r = doc(
        &s,
        dir.path(),
        &u,
        "spec.md",
        &fixture("spec.md"),
        None,
        "his",
    )
    .unwrap();
    let meta = strings(
        &s,
        &format!("SELECT meta_json FROM submissions WHERE id = {}", r.id),
    )
    .remove(0);
    assert_eq!(
        serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(&meta)
            .unwrap()
            .keys()
            .collect::<Vec<_>>(),
        ["filename", "bytes"]
    );
}

#[test]
fn docx_and_pdf_produce_chunks() {
    let (s, dir, u) = hub();
    assert!(
        doc(
            &s,
            dir.path(),
            &u,
            "spec.docx",
            &fixture("spec.docx"),
            None,
            "his"
        )
        .unwrap()
        .chunks
            >= 1
    );
    assert!(
        doc(
            &s,
            dir.path(),
            &u,
            "spec.pdf",
            &fixture("spec.pdf"),
            None,
            "his"
        )
        .unwrap()
        .chunks
            >= 1
    );
}

#[test]
fn vietnamese_text_is_searchable_without_diacritics() {
    let (s, dir, u) = hub();
    doc(
        &s,
        dir.path(),
        &u,
        "spec.md",
        &fixture("spec.md"),
        None,
        "his",
    )
    .unwrap();
    assert_eq!(
        count(
            &s,
            "SELECT count(*) FROM chunk_fts WHERE chunk_fts MATCH 'canh bao tuong tac'"
        ),
        1
    );
}

#[test]
fn scan_pdf_stores_the_submission_with_0_chunks_and_reason() {
    let (s, dir, u) = hub();
    let r = doc(
        &s,
        dir.path(),
        &u,
        "scan.pdf",
        &fixture("scan.pdf"),
        None,
        "his",
    )
    .unwrap();
    assert_eq!((r.chunks, r.reason), (0, Some(Reason::NoText)));
    assert_eq!(count(&s, "SELECT count(*) FROM submissions"), 1);
    assert_eq!(count(&s, "SELECT count(*) FROM chunk"), 0);
    assert!(dir
        .path()
        .join("submissions")
        .join(r.id.to_string())
        .join("scan.pdf")
        .exists());
}

#[test]
fn empty_md_stores_0_chunks_without_failing() {
    let (s, dir, u) = hub();
    assert_eq!(
        doc(&s, dir.path(), &u, "empty.md", &[], None, "his")
            .unwrap()
            .chunks,
        0
    );
}

#[test]
fn xlsx_is_unsupported_and_nothing_is_stored() {
    let (s, dir, u) = hub();
    assert_eq!(
        http_error(&doc(&s, dir.path(), &u, "a.xlsx", &[1], None, "his").unwrap_err()),
        (422, "unsupported".to_string())
    );
    expect_nothing_stored(&s, dir.path());
}

#[test]
fn corrupt_pdf_is_invalid_document_and_nothing_is_stored() {
    let (s, dir, u) = hub();
    assert_eq!(
        http_error(&doc(&s, dir.path(), &u, "x.pdf", b"junk", None, "his").unwrap_err()),
        (422, "invalid_document".to_string())
    );
    expect_nothing_stored(&s, dir.path());
}

#[test]
fn unknown_project_is_404() {
    let (s, dir, u) = hub();
    assert_eq!(
        http_error(&doc(&s, dir.path(), &u, "spec.md", &[65], None, "nope").unwrap_err()),
        (404, "project_not_found".to_string())
    );
    expect_nothing_stored(&s, dir.path());
}

#[test]
fn secret_in_document_or_note_is_rejected_and_never_echoed() {
    let (s, dir, u) = hub();
    let secret = "AKIAABCDEFGHIJKLMNOP";
    let e = doc(
        &s,
        dir.path(),
        &u,
        "s.md",
        format!("key {secret}").as_bytes(),
        None,
        "his",
    )
    .unwrap_err();
    assert_eq!(http_error(&e), (422, "secret_found".to_string()));
    assert!(!format!("{e:?}").contains(secret));
    let e = doc(
        &s,
        dir.path(),
        &u,
        "ok.md",
        b"fine",
        Some(&format!("key {secret}")),
        "his",
    )
    .unwrap_err();
    assert_eq!(http_error(&e), (422, "secret_found".to_string()));
    expect_nothing_stored(&s, dir.path());
}

#[test]
fn filename_with_path_separators_is_stored_by_basename_only() {
    let (s, dir, u) = hub();
    let r = doc(
        &s,
        dir.path(),
        &u,
        "../../etc/passwd.md",
        "# Tiêu đề\nnội dung".as_bytes(),
        None,
        "his",
    )
    .unwrap();
    let list = |p: std::path::PathBuf| {
        let mut v: Vec<String> = std::fs::read_dir(p)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        v.sort();
        v
    };
    assert_eq!(
        list(dir.path().join("submissions").join(r.id.to_string())),
        ["passwd.md"]
    );
    let meta = strings(
        &s,
        &format!("SELECT meta_json FROM submissions WHERE id = {}", r.id),
    )
    .remove(0);
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&meta).unwrap()["filename"],
        "passwd.md"
    );
    assert_eq!(
        strings(
            &s,
            &format!("SELECT file FROM chunk WHERE submission_id = {}", r.id)
        )[0],
        "passwd.md"
    );
    assert_eq!(list(dir.path().join("submissions")), [r.id.to_string()]);
}

#[test]
fn windows_style_separators_are_stripped_too() {
    let (s, dir, u) = hub();
    let r = doc(
        &s,
        dir.path(),
        &u,
        "C:\\docs\\spec.md",
        "nội dung".as_bytes(),
        None,
        "his",
    )
    .unwrap();
    assert_eq!(
        std::fs::read_dir(dir.path().join("submissions").join(r.id.to_string()))
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect::<Vec<_>>(),
        ["spec.md"]
    );
}

#[test]
fn session_note_stores_one_chunk_with_origin_note_feature_codes_and_note_md() {
    let (s, dir, u) = hub();
    enroll_his(&s, &new_user(&s, "dev", Role::Dev), "his", "his-server");
    know_feature(&s, "his", "his-server", "M02F00720"); // an index of the repo has this feature
    let id = note(
        &s,
        dir.path(),
        &u,
        "Đã sửa M02F00720 cảnh báo tương tác",
        "his",
    )
    .unwrap();
    assert!(id > 0);
    let (kind, submitter, repo, branch, commit, payload): (String, i64, String, String, String, String) = s
        .read(|c| {
            Ok(c.query_row("SELECT kind, submitter_id, repo, branch, \"commit\", payload_path FROM submissions WHERE id = ?1", [id], |x| Ok((x.get(0)?, x.get(1)?, x.get(2)?, x.get(3)?, x.get(4)?, x.get(5)?)))?)
        })
        .unwrap();
    assert_eq!(
        (
            kind.as_str(),
            submitter,
            repo.as_str(),
            branch.as_str(),
            commit.as_str()
        ),
        ("session-note", u.id, "his-server", "main", "abc123")
    );
    assert_eq!(strings(&s, &format!("SELECT origin || '|' || features || '|' || text || '|' || rsk FROM chunk WHERE submission_id = {id}")), ["note|[\"M02F00720\"]|Đã sửa M02F00720 cảnh báo tương tác|1|his-server|main"]);
    assert_eq!(
        std::fs::read_to_string(dir.path().join(payload).join("note.md")).unwrap(),
        "Đã sửa M02F00720 cảnh báo tương tác"
    );
    assert_eq!(
        count(
            &s,
            "SELECT count(*) FROM chunk_fts WHERE chunk_fts MATCH 'canh bao tuong tac'"
        ),
        1
    );
}

#[test]
fn session_note_secret_is_rejected_and_nothing_is_stored() {
    let (s, dir, u) = hub();
    assert_eq!(
        http_error(&note(&s, dir.path(), &u, "token AKIAABCDEFGHIJKLMNOP", "his").unwrap_err()),
        (422, "secret_found".to_string())
    );
    expect_nothing_stored(&s, dir.path());
}

#[test]
fn session_note_unknown_project_is_404() {
    let (s, dir, u) = hub();
    assert_eq!(
        http_error(&note(&s, dir.path(), &u, "x", "nope").unwrap_err()),
        (404, "project_not_found".to_string())
    );
    expect_nothing_stored(&s, dir.path());
}
