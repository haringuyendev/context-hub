//! Port of tests/engine-build.test.ts, plus the cache, mixed-language, secret and roundtrip cases of Task 10.
mod common;

use common::{clear_workdir, commit_all, copy_dir, fixture_repo, fixtures, git, init_repo};
use ctxhub_core::config::workdir_of;
use ctxhub_core::format::{is_valid_index, IndexJson, Warning};
use ctxhub_index::assemble::{throw_if_secrets, SecretFoundError, SecretLocation};
use ctxhub_index::build::{
    build_index, build_with_cache, BuildOptions, BuildStats, ENGINE_VERSION,
};
use ctxhub_index::cache::ParseCache;
use ctxhub_index::lang;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;

const CONTROLLER: &str = "HIS.API/Controllers/M02/M02F00720Controller.cs";

fn opts(dir: &Path) -> BuildOptions {
    common::clear_workdir();
    BuildOptions {
        repo: dir.to_path_buf(),
        full: false,
        graph_json: None,
    }
}

/// One build with the cache under the repo's own workdir; returns what the TS tests read from `stats`.
fn build(dir: &Path) -> (IndexJson, BuildStats, ParseCache) {
    let cache = ParseCache::open(&workdir_of(dir), ENGINE_VERSION, false).unwrap();
    let (index, stats) = build_with_cache(&opts(dir), &cache).unwrap();
    (index, stats, cache)
}

fn build_in(dir: &Path, workdir: &Path, full: bool) -> (IndexJson, BuildStats, ParseCache) {
    clear_workdir();
    let cache = ParseCache::open(workdir, ENGINE_VERSION, full).unwrap();
    let (index, stats) = build_with_cache(&BuildOptions { full, ..opts(dir) }, &cache).unwrap();
    (index, stats, cache)
}

/// Fixture copy in a fresh git repo with two commits.
fn fixture_repo_two_commits() -> tempfile::TempDir {
    let dir = fixture_repo("mini-his");
    std::fs::write(
        dir.path().join("docs/notes.md"),
        "# Notes\n\nM02F00720 ghi chú.\n",
    )
    .unwrap();
    commit_all(dir.path(), "docs(M02F00720): notes");
    dir
}

const SECRET_CONTROLLER: &str = "namespace HIS.API.Controllers.M02
{
    public class M02F00999Controller : ControllerBase
    {
        public void Connect()
        {
            var password = \"supersecret123\";
        }
    }
}
";

fn warn(file: &str, reason: &str) -> Warning {
    Warning {
        file: file.into(),
        reason: reason.into(),
    }
}

fn cleared(mut i: IndexJson) -> IndexJson {
    i.indexed_at = String::new();
    i
}

#[test]
fn fixture_repo_features_endpoints_commits_ancestors_no_warnings() {
    let dir = fixture_repo_two_commits();
    let (index, stats, cache) = build(dir.path());

    assert_eq!(
        index.engine_version,
        format!("rust-{}", env!("CARGO_PKG_VERSION"))
    );
    assert_eq!(index.branch, "main");
    assert_eq!(index.commit, git(dir.path(), &["rev-parse", "HEAD"]));
    assert_eq!(
        index.ancestors,
        vec![git(dir.path(), &["rev-parse", "HEAD~1"])]
    );
    assert_eq!(index.commits.len(), 2);
    assert_eq!(index.warnings, vec![]);

    let m02 = index
        .features
        .iter()
        .find(|f| f.code == "M02F00720")
        .unwrap();
    // a cluster named by the code its files share sits in their folder
    assert_eq!(m02.module, "m02");
    assert_eq!(
        m02.name.as_deref(),
        Some("Chỉ định thuốc, dịch truyền, y lệnh")
    );
    assert!(m02.files.contains(&CONTROLLER.to_string()));
    // a feature lists code files; the spec that names the code carries the feature on its chunks
    assert!(index
        .docs
        .iter()
        .any(|d| d.file == "docs/specs/M02F00720-spec.md" && d.features.contains(&m02.code)));
    assert_eq!(
        index
            .features
            .iter()
            .find(|f| f.code == "IAMF40030")
            .and_then(|f| f.name.as_deref()),
        Some("Quản lý người dùng")
    );

    assert!(!index.endpoints.is_empty());
    assert!(!index.handlers.is_empty());
    assert!(!index.services.is_empty());
    assert!(!index.entities.is_empty());
    assert_eq!(index.migrations.len(), 1);
    assert_eq!(
        index
            .reports
            .iter()
            .map(|r| r.code.as_str())
            .collect::<Vec<_>>(),
        vec!["R04R90001"]
    );
    assert_eq!(index.tests.len(), 1);
    assert!(!index.calls.is_empty());
    assert!(index.docs.iter().all(|d| d.file.starts_with("docs/")));

    // body kept only under Controllers/, Features/Command|Query/, Service/
    let with_body: Vec<&str> = index
        .symbols
        .iter()
        .filter(|s| s.body.is_some())
        .map(|s| s.loc.file.as_str())
        .collect();
    assert!(with_body.contains(&CONTROLLER));
    assert!(!with_body.iter().any(|f| f.starts_with("HIS.Tests/")));
    let id = format!("{CONTROLLER}#M02F00720Controller.CUPrescription");
    assert_eq!(
        index
            .symbols
            .iter()
            .find(|s| s.id == id)
            .and_then(|s| s.feature.as_deref()),
        Some("M02F00720")
    );

    assert_eq!(stats.files, 11);
    assert_eq!(cache.csharp_parsed(), 6);
    // plus scripts/run-tests.ts: every indexable language is parsed now
    assert_eq!(cache.misses(), 7);
    assert_eq!(cache.hits(), 0);
    assert!(dir.path().join(".ctxhub/cache").exists());
}

#[test]
fn second_run_hits_the_cache_an_edited_file_and_full_are_parsed_again() {
    let dir = fixture_repo_two_commits();
    let work = tempfile::tempdir().unwrap();
    let (first, _, c1) = build_in(dir.path(), work.path(), false);
    let parsed = c1.misses();
    let (second, _, c2) = build_in(dir.path(), work.path(), false);
    assert_eq!(c2.hits(), parsed);
    assert_eq!(c2.misses(), 0);
    assert_eq!(cleared(second), cleared(first));
    assert!(!dir.path().join(".ctxhub").exists());

    let file = dir.path().join(CONTROLLER);
    std::fs::write(
        &file,
        std::fs::read_to_string(&file).unwrap() + "\n// edited\n",
    )
    .unwrap();
    let (_, _, c3) = build_in(dir.path(), work.path(), false);
    assert_eq!((c3.misses(), c3.hits()), (1, parsed - 1));

    let (_, _, full) = build_in(dir.path(), work.path(), true);
    assert_eq!((full.misses(), full.hits()), (parsed, 0));
}

#[test]
fn untracked_files_are_not_indexed() {
    let dir = fixture_repo_two_commits();
    std::fs::create_dir_all(dir.path().join(".worktrees/x")).unwrap();
    std::fs::write(dir.path().join(".worktrees/x/Skill.md"), "# M02F00720\n").unwrap();
    let (index, stats, _) = build(dir.path());
    assert_eq!(stats.files, 11);
    assert!(!index.docs.iter().any(|d| d.file.contains(".worktrees")));
}

#[test]
fn a_secret_in_a_method_body_or_a_doc_is_redacted_line_by_line_and_reported_as_a_warning() {
    let dir = fixture_repo_two_commits();
    let file = "HIS.API/Controllers/M02/M02F00999Controller.cs";
    std::fs::write(dir.path().join(file), SECRET_CONTROLLER).unwrap();
    std::fs::write(
        dir.path().join("docs/creds.md"),
        "# Creds\n\nintro\ntoken: abcdefgh12345\nend\n",
    )
    .unwrap();
    commit_all(dir.path(), "feat: connect");
    let (index, _, _) = build(dir.path());

    let json = serde_json::to_string(&index).unwrap();
    assert!(!json.contains("supersecret123"));
    assert!(!json.contains("abcdefgh12345"));
    let body = index
        .symbols
        .iter()
        .find(|s| s.id == format!("{file}#M02F00999Controller.Connect"))
        .unwrap()
        .body
        .clone()
        .unwrap();
    assert_eq!(
        body.split('\n').collect::<Vec<_>>(),
        vec!["{", "/* [ctxhub: redacted password_assign] */", "        }"]
    );
    assert_eq!(
        index
            .docs
            .iter()
            .find(|d| d.file == "docs/creds.md")
            .unwrap()
            .text,
        "intro\n[ctxhub: redacted password_assign]\nend"
    );
    assert_eq!(
        index.warnings,
        vec![
            warn(file, "redacted:password_assign:7"),
            warn("docs/creds.md", "redacted:password_assign:4")
        ]
    );
}

#[test]
fn secrets_in_a_signature_default_an_attribute_a_doc_heading_and_a_commit_message_are_redacted() {
    let dir = fixture_repo_two_commits();
    let file = "HIS.API/Controllers/M02/M02F00998Controller.cs";
    std::fs::write(
        dir.path().join(file),
        [
            "namespace HIS.API.Controllers.M02",
            "{",
            "    [Route(\"api/x?token=abcdefgh12345\")]",
            "    public class M02F00998Controller : ControllerBase",
            "    {",
            "        public void Connect(string password = \"supersecret123\") { }",
            "    }",
            "}",
            "",
        ]
        .join("\n"),
    )
    .unwrap();
    std::fs::write(
        dir.path().join("docs/probe.md"),
        "# Probe\n\n## token: headingsecret99\n\nbody text\n",
    )
    .unwrap();
    commit_all(dir.path(), "feat: password=commitsecret77");
    let (index, _, _) = build(dir.path());
    let head = git(dir.path(), &["rev-parse", "HEAD"]);

    let json = serde_json::to_string(&index).unwrap();
    for s in [
        "abcdefgh12345",
        "supersecret123",
        "headingsecret99",
        "commitsecret77",
    ] {
        assert!(!json.contains(s), "{s}");
    }
    let redacted: Vec<Warning> = index
        .warnings
        .iter()
        .filter(|w| w.reason.starts_with("redacted:"))
        .cloned()
        .collect();
    assert_eq!(
        redacted,
        vec![
            warn(file, "redacted:password_assign:3"),
            warn(file, "redacted:password_assign:6"),
            warn("docs/probe.md", "redacted:password_assign:5"),
            warn(&format!("git:{head}"), "redacted:password_assign:1"),
        ]
    );
    let cls = index
        .symbols
        .iter()
        .find(|s| s.id == format!("{file}#M02F00998Controller"))
        .unwrap();
    assert_eq!(
        cls.attr_args,
        Some(BTreeMap::from([(
            "Route".to_string(),
            "[ctxhub: redacted password_assign]".to_string()
        )]))
    );
    assert_eq!(
        index.commits[0].message,
        "[ctxhub: redacted password_assign]"
    );
}

#[test]
fn throw_if_secrets_throws_secret_found_error_when_a_hit_survives_redaction() {
    let dir = fixture_repo_two_commits();
    let (mut index, _, _) = build(dir.path());
    assert!(throw_if_secrets(&index, &HashMap::new()).is_ok());
    let (file, line) = (index.docs[0].file.clone(), index.docs[0].loc.line);
    index.docs[0].text = "a\npassword = \"supersecret123\"".into();
    let err: SecretFoundError = throw_if_secrets(&index, &HashMap::new()).unwrap_err();
    assert_eq!(
        err.hits,
        vec![SecretLocation {
            file,
            line: line as usize + 1,
            rule: "password_assign".into()
        }]
    );
    assert!(!err.to_string().contains("supersecret123"));

    // any string leaf is checked, not only bodies and texts
    index.docs[0].text = "clean".into();
    index.endpoints[0].route = "api/x?token=abcdefgh12345".into();
    assert!(throw_if_secrets(&index, &HashMap::new()).is_err());
}

#[test]
fn a_parse_error_becomes_a_warning_not_a_failure() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("src")).unwrap();
    std::fs::write(
        dir.path().join("src/Broken.cs"),
        "public class Broken { void X( { }",
    )
    .unwrap();
    let index = build_index(&opts(dir.path())).unwrap();
    assert_eq!(index.warnings, vec![warn("src/Broken.cs", "parse_error")]);
}

#[test]
fn the_index_is_named_after_the_enrolled_repo_not_the_folder_or_the_origin() {
    let cached = fixture_repo_two_commits(); // remoteless, folder basename is random: enrolled with --name billing
    std::fs::create_dir_all(cached.path().join(".ctxhub")).unwrap();
    std::fs::write(
        cached.path().join(".ctxhub/repo.json"),
        r#"{"project":"example","repo":"billing","conventions":"his-server"}"#,
    )
    .unwrap();
    assert_eq!(build_index(&opts(cached.path())).unwrap().repo, "billing");

    let own = fixture_repo_two_commits(); // an origin whose last segment differs from the configured name
    git(
        own.path(),
        &[
            "remote",
            "add",
            "origin",
            "git@gitlab.example.com:example/his-server.git",
        ],
    );
    std::fs::write(
        own.path().join("ctxhub.json"),
        r#"{"project":"example","repo":"his-main"}"#,
    )
    .unwrap();
    assert_eq!(build_index(&opts(own.path())).unwrap().repo, "his-main");

    let bare = fixture_repo_two_commits(); // no configured name: the origin's last segment, as before
    git(
        bare.path(),
        &[
            "remote",
            "add",
            "origin",
            "git@gitlab.example.com:example/his-server.git",
        ],
    );
    assert_eq!(build_index(&opts(bare.path())).unwrap().repo, "his-server");
}

#[test]
fn non_git_directory_walk_output_as_is_empty_git_metadata() {
    let dir = tempfile::tempdir().unwrap();
    copy_dir(&fixtures().join("mini-his"), dir.path());
    let (index, stats, _) = build(dir.path());
    assert_eq!(stats.files, 10);
    assert_eq!((index.branch.as_str(), index.commit.as_str()), ("", ""));
    assert!(index.ancestors.is_empty() && index.commits.is_empty());
    assert!(index.features.iter().any(|f| f.code == "M02F00720"));
}

#[test]
fn empty_repo_gives_an_empty_index() {
    let dir = tempfile::tempdir().unwrap();
    init_repo(dir.path(), "main");
    let (index, stats, cache) = build(dir.path());
    assert_eq!(stats.files, 0);
    assert_eq!((cache.misses(), cache.hits()), (0, 0));
    assert_eq!(index.commit, "");
    assert!(
        index.features.is_empty()
            && index.symbols.is_empty()
            && index.docs.is_empty()
            && index.warnings.is_empty()
    );
}

#[test]
fn unchanged_files_are_not_reparsed() {
    let dir = fixture_repo_two_commits();
    let work = tempfile::tempdir().unwrap();
    let (_, _, first) = build_in(dir.path(), work.path(), false);
    assert!(first.misses() > 0);
    let (_, _, second) = build_in(dir.path(), work.path(), false);
    assert_eq!(second.misses(), 0);

    let file = dir
        .path()
        .join("HIS.Server/Service/M02/M02F00720Service.cs");
    std::fs::write(
        &file,
        std::fs::read_to_string(&file).unwrap() + "\n// touched\n",
    )
    .unwrap();
    let (_, _, third) = build_in(dir.path(), work.path(), false);
    assert_eq!(third.misses(), 1);
}

#[test]
fn indexes_mixed_language_repo() {
    let dir = tempfile::tempdir().unwrap();
    copy_dir(&fixtures().join("langs"), dir.path());
    let index = build_index(&opts(dir.path())).unwrap();
    assert_eq!(index.warnings, vec![]);
    let seen: BTreeSet<&str> = index
        .symbols
        .iter()
        .filter_map(|s| lang::for_path(&s.loc.file))
        .map(|l| l.id)
        .collect();
    for l in lang::all() {
        assert!(seen.contains(l.id), "no symbol of {}: {seen:?}", l.id);
    }
}

#[test]
fn secret_in_source_is_redacted() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("HIS.API/Controllers/M02")).unwrap();
    std::fs::write(
        dir.path().join("HIS.API/Controllers/M02/M02F00997Controller.cs"),
        "public class M02F00997Controller\n{\n    public void Run()\n    {\n        var password = \"hunter2hunter2\";\n    }\n}\n",
    )
    .unwrap();
    std::fs::write(
        dir.path().join("settings.py"),
        "password = \"hunter2hunter2\"\n\ndef load():\n    return 1\n",
    )
    .unwrap();
    std::fs::write(
        dir.path().join("docs.md"),
        "# Doc\n\npassword = \"hunter2hunter2\"\n",
    )
    .unwrap();
    let index = build_index(&opts(dir.path())).unwrap();
    assert!(!serde_json::to_string(&index)
        .unwrap()
        .contains("hunter2hunter2"));
    assert!(index
        .warnings
        .iter()
        .any(|w| w.reason.starts_with("redacted:password_assign")));
}

#[test]
fn graph_has_routes_flows_di_and_mediatr_edges_and_symbol_ids_are_unique() {
    let dir = tempfile::tempdir().unwrap();
    copy_dir(&fixtures().join("mini-his"), dir.path());
    std::fs::write(dir.path().join("Overloads.cs"), "public class Over\n{\n    public void Run(int a) { }\n    public void Run(string a) { }\n}\n").unwrap();
    let index = build_index(&opts(dir.path())).unwrap();
    let graph = index.graph.as_ref().unwrap();

    let kinds: BTreeSet<&str> = graph.edges.iter().map(|e| e.kind.as_str()).collect();
    assert!(!graph.routes.is_empty() && !graph.flows.is_empty());
    for kind in ["handles_route", "injects", "calls"] {
        assert!(kinds.contains(kind), "no {kind} edge in {kinds:?}");
    }
    // both overloads share one id: the first stays
    let runs: Vec<_> = index
        .symbols
        .iter()
        .filter(|s| s.id == "Overloads.cs#Over.Run")
        .collect();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].loc.line, 3);
    let ids: BTreeSet<&str> = index.symbols.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(ids.len(), index.symbols.len());
}

#[test]
fn build_index_roundtrips_through_the_core_format() {
    let dir = tempfile::tempdir().unwrap();
    copy_dir(&fixtures().join("mini-his"), dir.path());
    let index = build_index(&opts(dir.path())).unwrap();
    let value = serde_json::to_value(&index).unwrap();
    assert!(is_valid_index(&value));
    let back: IndexJson = serde_json::from_value(value.clone()).unwrap();
    assert_eq!(serde_json::to_value(&back).unwrap(), value);
    assert_eq!(back, index);
    assert!(index.graph.is_some());
}

#[test]
fn a_moved_csharp_file_hits_the_cache_and_matches_a_direct_parse() {
    clear_workdir();
    let work = tempfile::tempdir().unwrap();
    let cache = ParseCache::open(work.path(), ENGINE_VERSION, false).unwrap();
    let src = std::fs::read_to_string(fixtures().join("mini-his").join(CONTROLLER)).unwrap();
    let first = cache.csharp(CONTROLLER, &src);
    assert_eq!((cache.csharp_parsed(), cache.hits()), (1, 0));
    assert_eq!(first, ctxhub_index::csharp::parse_csharp(CONTROLLER, &src));
    let moved = cache.csharp("Elsewhere/Moved.cs", &src);
    assert_eq!((cache.csharp_parsed(), cache.hits()), (1, 1));
    assert_eq!(
        moved,
        ctxhub_index::csharp::parse_csharp("Elsewhere/Moved.cs", &src)
    );
}

#[cfg(unix)]
#[test]
fn an_unreadable_file_becomes_a_warning() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("src")).unwrap();
    let locked = dir.path().join("src/Locked.cs");
    std::fs::write(&locked, "public class Locked { }").unwrap();
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
    if std::fs::read(&locked).is_ok() {
        return; // running as root: the file stays readable
    }
    let index = build_index(&opts(dir.path())).unwrap();
    assert_eq!(index.warnings, vec![warn("src/Locked.cs", "unreadable")]);
}

#[test]
fn engine_version_follows_the_crate_version() {
    assert_eq!(ENGINE_VERSION, concat!("rust-", env!("CARGO_PKG_VERSION")));
    assert_eq!(
        env!("CARGO_PKG_VERSION"),
        "1.0.0",
        "one version for the crates, the plugin and serverInfo (hub/Cargo.toml)"
    );
}
