//! FastAPI: `@app.get("/x")` and `@router.post("/x")` on `FastAPI()` apps and `APIRouter(prefix=...)` routers, with the
//! prefixes `include_router(router, prefix=...)` adds. Routes are read from decorators and source text.

use super::python::{imports_package, router_routes, verb_of, Args, RouterSpec};
use super::Framework;
use crate::resolve::ParsedFiles;
use ctxhub_core::format::GRoute;

const SPEC: RouterSpec = RouterSpec {
    framework: "fastapi",
    ctors: "FastAPI|APIRouter",
    prefix_kw: "prefix",
    mount_calls: "include_router",
    mount_prefix_kw: "prefix",
    override_prefix: false,
    verbs,
};

fn verbs(attr: &str, args: &Args) -> Vec<String> {
    if attr != "api_route" {
        return verb_of(attr).into_iter().collect();
    }
    let methods = args.strings("methods");
    if methods.is_empty() {
        vec!["GET".into()]
    } else {
        methods.iter().map(|m| m.to_uppercase()).collect()
    }
}

pub struct FastApi;

impl Framework for FastApi {
    fn id(&self) -> &'static str {
        "fastapi"
    }

    fn detect(&self, files: &ParsedFiles) -> bool {
        imports_package(files, "fastapi")
    }

    fn routes(&self, files: &ParsedFiles) -> Vec<GRoute> {
        router_routes(&SPEC, files)
    }
}
