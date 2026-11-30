//! His-server convention: the routes are exactly the endpoint table `conventions::extract_endpoints` builds.
//! Port of engine/graph/entry-hisserver.ts.

use super::{is_cs_path, Framework, Repo};
use crate::conventions::extract_endpoints;
use crate::resolve::ParsedFiles;
use crate::route_path::normalize;
use ctxhub_core::config::{Conventions, CtxhubConfig, HIS_SERVER_FEATURE_REGEX};
use ctxhub_core::format::GRoute;
use regex::Regex;
use std::sync::LazyLock;

static CONTROLLER_FILE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(^|/)Controllers/.*\.cs$").unwrap());

/// The config used when a repo gives none: his-server conventions, default feature codes.
pub fn default_config() -> CtxhubConfig {
    CtxhubConfig {
        project: String::new(),
        repo: String::new(),
        conventions: Conventions::HisServer,
        default_branch: "main".into(),
        feature_regex: HIS_SERVER_FEATURE_REGEX.into(),
        exclude: Vec::new(),
        server_url: None,
    }
}

pub(crate) fn his_server_routes(repo: &Repo) -> Vec<GRoute> {
    let cfg = default_config();
    let mut routes = Vec::new();
    for file in repo.cs_paths().filter(|f| CONTROLLER_FILE.is_match(f)) {
        for e in extract_endpoints(file, repo.symbols_in(file), repo.raw_calls_in(file), &cfg) {
            let handler = format!("{file}#{}.{}", e.controller, e.method);
            if repo.has_symbol(&handler) {
                routes.push(GRoute {
                    verb: e.verb,
                    path: normalize(&e.route),
                    handler,
                    framework: "his-server".into(),
                });
            }
        }
    }
    routes
}

pub struct HisServer;

impl Framework for HisServer {
    fn id(&self) -> &'static str {
        "hisserver"
    }

    fn detect(&self, files: &ParsedFiles) -> bool {
        files
            .sources
            .keys()
            .any(|f| is_cs_path(f) && CONTROLLER_FILE.is_match(f))
    }

    fn routes(&self, files: &ParsedFiles) -> Vec<GRoute> {
        his_server_routes(&Repo::new(files))
    }
}
