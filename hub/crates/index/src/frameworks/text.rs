//! Small helpers the route frameworks of every language share.

use ctxhub_core::format::GRoute;
use std::collections::HashSet;

/// The routes without repeats of (verb, path, handler).
pub(crate) fn dedupe(routes: Vec<GRoute>) -> Vec<GRoute> {
    let mut seen = HashSet::new();
    routes
        .into_iter()
        .filter(|r| seen.insert(format!("{} {} {}", r.verb, r.path, r.handler)))
        .collect()
}
