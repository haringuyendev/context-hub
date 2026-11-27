//! Read queries over the unified graph: ports of src/queries/*.ts and src/ref.ts. Every function takes a read connection
//! (`Store::read(|c| ...)`) and answers like its TS twin: the data, or an [common::Empty] saying why there is none.
pub mod code;
pub mod common;
pub mod fast_search;
pub mod feature_overview;
pub mod flows;
pub mod graph_impact;
pub mod history;
pub mod impact_reply;
pub mod links;
pub mod memory;
pub mod search;
pub mod source;
pub mod symbol_overview;
pub mod symbols;
pub mod r#ref;
