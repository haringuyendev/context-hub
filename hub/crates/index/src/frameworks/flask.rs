//! Flask: `@app.route("/x", methods=[...])` and the `@app.get` shortcuts on `Flask()` apps and `Blueprint(url_prefix=...)`
//! blueprints; a `url_prefix` given to `register_blueprint` replaces the blueprint's own, as Flask does.

use super::python::{imports_package, router_routes, verb_of, Args, RouterSpec};
use super::Framework;
use crate::resolve::ParsedFiles;
use ctxhub_core::format::GRoute;

const SPEC: RouterSpec = RouterSpec {
    framework: "flask",
    ctors: "Flask|Blueprint",
    prefix_kw: "url_prefix",
    mount_calls: "register_blueprint",
    mount_prefix_kw: "url_prefix",
    override_prefix: true,
    verbs,
};

/// `route` serves GET unless `methods` says otherwise.
fn verbs(attr: &str, args: &Args) -> Vec<String> {
    if attr != "route" {
        return verb_of(attr).into_iter().collect();
    }
    let methods = args.strings("methods");
    if methods.is_empty() {
        vec!["GET".into()]
    } else {
        methods.iter().map(|m| m.to_uppercase()).collect()
    }
}

pub struct Flask;

impl Framework for Flask {
    fn id(&self) -> &'static str {
        "flask"
    }

    fn detect(&self, files: &ParsedFiles) -> bool {
        imports_package(files, "flask")
    }

    fn routes(&self, files: &ParsedFiles) -> Vec<GRoute> {
        router_routes(&SPEC, files)
    }
}
