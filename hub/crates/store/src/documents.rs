//! Plain text of a submitted file (md, txt, docx, pdf), chosen by its extension; mirrors src/documents.ts.
use crate::auth::HttpError;
use anyhow::Result;
use std::io::Read;

/// A PDF with fewer trimmed characters than this is treated as a scan with no text layer.
const MIN_PDF_CHARS: usize = 20;

/// Why a file yielded no usable text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    /// A PDF with no text layer.
    NoText,
    /// An extension the hub does not read.
    Unsupported,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Extracted {
    pub text: String,
    pub reason: Option<Reason>,
}

fn invalid() -> anyhow::Error {
    HttpError::new(422, "invalid_document").into()
}

/// Like [extract_text] but keeps the reason: a scanned PDF and an unsupported extension come back with `reason` set
/// instead of failing. A corrupt PDF or docx is an `HttpError` 422 `invalid_document`.
pub fn extract(filename: &str, bytes: &[u8]) -> Result<Extracted> {
    let ext = filename
        .rsplit(['/', '\\'])
        .next()
        .and_then(|f| f.rsplit_once('.'))
        .map(|(_, e)| e.to_lowercase());
    match ext.as_deref() {
        Some("md" | "txt") => Ok(Extracted {
            text: String::from_utf8_lossy(bytes).into_owned(),
            reason: None,
        }),
        Some("pdf") => {
            let text = read_pdf(bytes)?;
            let reason = (text.trim().chars().count() < MIN_PDF_CHARS).then_some(Reason::NoText);
            Ok(Extracted { text, reason })
        }
        Some("docx") => Ok(Extracted {
            text: read_docx(bytes)?,
            reason: None,
        }),
        _ => Ok(Extracted {
            text: String::new(),
            reason: Some(Reason::Unsupported),
        }),
    }
}

/// The text of a submitted file. An unsupported extension is an `HttpError` 422 `unsupported`; a PDF with no text layer
/// returns its (near empty) text, use [extract] to tell it apart.
pub fn extract_text(filename: &str, bytes: &[u8]) -> Result<String> {
    let e = extract(filename, bytes)?;
    match e.reason {
        Some(Reason::Unsupported) => Err(HttpError::new(422, "unsupported").into()),
        _ => Ok(e.text),
    }
}

fn read_pdf(bytes: &[u8]) -> Result<String> {
    // The parser panics on some malformed files: contain that as an invalid document.
    match std::panic::catch_unwind(|| pdf_extract::extract_text_from_mem(bytes)) {
        Ok(Ok(text)) => Ok(text),
        _ => Err(invalid()),
    }
}

/// word/document.xml of the zip: one line per paragraph (`w:p`), `w:t` text joined, tabs and breaks kept as whitespace.
fn read_docx(bytes: &[u8]) -> Result<String> {
    use quick_xml::events::Event;
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|_| invalid())?;
    let mut xml = String::new();
    zip.by_name("word/document.xml")
        .map_err(|_| invalid())?
        .read_to_string(&mut xml)
        .map_err(|_| invalid())?;
    let mut reader = quick_xml::Reader::from_str(&xml);
    let (mut out, mut in_text) = (String::new(), false);
    loop {
        match reader.read_event().map_err(|_| invalid())? {
            Event::Start(e) if e.local_name().as_ref() == b"t" => in_text = true,
            Event::End(e) => match e.local_name().as_ref() {
                b"t" => in_text = false,
                b"p" => out.push_str("\n\n"),
                _ => {}
            },
            Event::Empty(e) => match e.local_name().as_ref() {
                b"tab" => out.push('\t'),
                b"br" => out.push('\n'),
                _ => {}
            },
            Event::Text(t) if in_text => out.push_str(&t.unescape().map_err(|_| invalid())?),
            Event::Eof => break,
            _ => {}
        }
    }
    Ok(out.trim_end().to_string())
}
