//! New in the Rust port: where the templates are found for every install layout (lookup order of `ctxhub_plugin::templates`).
mod common;

use ctxhub_plugin::templates::{template_path_in, WORK_NOTE};
use std::path::Path;

fn put(p: &Path, text: &str) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

#[test]
fn the_plugin_root_wins_then_bin_plugin_then_bin_parent_then_the_embedded_copy() {
    let d = tempfile::tempdir().unwrap();
    let (root, bin_dir, cfg) = (
        d.path().join("root"),
        d.path().join("p").join("bin"),
        d.path().join("cfg"),
    );
    let exe = bin_dir.join("ctxhub");
    let name = "work-note.md";
    // nothing on disk: the embedded copy, materialised under the config dir
    let got = template_path_in(name, Some(&root), Some(&exe), &cfg);
    assert_eq!(got, cfg.join("templates").join(name));
    assert_eq!(std::fs::read_to_string(&got).unwrap(), WORK_NOTE);
    // <bin dir>/../templates
    put(&d.path().join("p").join("templates").join(name), "parent");
    assert_eq!(
        template_path_in(name, Some(&root), Some(&exe), &cfg),
        d.path().join("p").join("templates").join(name)
    );
    // <bin dir>/plugin/templates beats it
    put(
        &bin_dir.join("plugin").join("templates").join(name),
        "beside",
    );
    assert_eq!(
        template_path_in(name, Some(&root), Some(&exe), &cfg),
        bin_dir.join("plugin").join("templates").join(name)
    );
    // the plugin root beats both
    put(&root.join("templates").join(name), "root");
    assert_eq!(
        template_path_in(name, Some(&root), Some(&exe), &cfg),
        root.join("templates").join(name)
    );
}

#[test]
fn a_stale_materialised_copy_is_rewritten() {
    let d = tempfile::tempdir().unwrap();
    let cfg = d.path().join("cfg");
    put(&cfg.join("templates").join("summary.md"), "old");
    let got = template_path_in("summary.md", None, None, &cfg);
    assert_eq!(
        std::fs::read_to_string(got).unwrap(),
        ctxhub_plugin::templates::SUMMARY
    );
}
