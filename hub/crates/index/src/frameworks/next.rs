//! Next.js App Router: `app/api/patients/route.ts` serves `/api/patients`, one route per exported verb function.
//! Port of engine/graph/entry-next.ts.

use super::{Framework, Repo};
use crate::resolve::ParsedFiles;
use crate::route_path::normalize;
use ctxhub_core::format::GRoute;
use regex::Regex;
use std::sync::LazyLock;

static ROUTE_FILE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?:^|/)app/(?:(.*)/)?route\.[jt]sx?$").unwrap());
static GROUP_DIR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\(.*\)$").unwrap());
const VERBS: [&str; 7] = ["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS"];

pub struct Next;

impl Framework for Next {
    fn id(&self) -> &'static str {
        "next"
    }

    fn detect(&self, files: &ParsedFiles) -> bool {
        files.sources.keys().any(|f| ROUTE_FILE.is_match(f))
    }

    fn routes(&self, files: &ParsedFiles) -> Vec<GRoute> {
        let repo = Repo::new(files);
        let mut routes = Vec::new();
        for file in repo.ts_paths() {
            let Some(hit) = ROUTE_FILE.captures(file) else {
                continue;
            };
            let dir = hit.get(1).map_or("", |m| m.as_str());
            // `(group)` folders add no segment
            let segments: Vec<&str> = dir
                .split('/')
                .filter(|seg| !GROUP_DIR.is_match(seg))
                .collect();
            let path = normalize(&segments.join("/"));
            for s in repo.symbols_in(file) {
                if s.container.is_none() && s.kind == "function" && VERBS.contains(&s.name.as_str())
                {
                    routes.push(GRoute {
                        verb: s.name.clone(),
                        path: path.clone(),
                        handler: s.id.clone(),
                        framework: "next".into(),
                    });
                }
            }
        }
        routes
    }
}
