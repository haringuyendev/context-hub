//! The reply cap and paging of every read tool. The implementation lives in the store (flows, impact and source page their own
//! answers); this module re-exports it and adds the server's `Reply` (a reply with the size it had before paging) and `cap`.
pub use ctxhub_store::reply::*;
pub use ctxhub_store::usage::{
    note_source, page_items_sourced, page_object_sourced, source_bytes_of, Sourced as Reply,
};

/// Where a text cut by [cap] goes on: an opaque, tamper-evident position (valid for this process only).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cursor(pub String);

/// `text` cut to at most `max` bytes on a character boundary, and, when something was cut, the cursor of the cut.
pub fn cap(text: String, max: usize) -> (String, Option<Cursor>) {
    if text.len() <= max {
        return (text, None);
    }
    let cut = cut_text(&text, max);
    let cursor = Cursor(encode_cursor("cap", cut.len()));
    (cut, Some(cursor))
}
