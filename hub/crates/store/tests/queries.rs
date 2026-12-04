//! Port of tests/server-queries.test.ts (search, getFeature, getSymbol, impact, timeline, listProjects, listFeatures, getSource,
//! logTool, pruned sources, entity linkage, scale, empty hub) plus centrality_only_breaks_ties.
mod common;

use common::{
    copy_dir, count, enroll_his, fixtures, git, index_dir, init_repo, init_repo_on, new_user,
    store_with_projects, submit, synthetic_index,
};
use ctxhub_core::format::{DocChunk, Endpoint, Entity, Feature, IndexJson, Loc, Migration, Symbol};
use ctxhub_store::auth::Role;
use ctxhub_store::queries::code::{
    feature_section, feature_summary, get_feature, list_features, FeatureFull, FEATURE_SECTIONS,
};
use ctxhub_store::queries::common::{Answer, Source, SourceKind};
use ctxhub_store::queries::flows::{find_flows, FlowOptions};
use ctxhub_store::queries::history::{list_projects, log_tool, timeline, TimelineFilter};
use ctxhub_store::queries::impact_reply::{impact_reply, ImpactReplyOptions};
use ctxhub_store::queries::search::{
    search, search_limit, SearchHit, SearchKind, SearchOptions, SEARCH_MAX,
};
use ctxhub_store::queries::source::{get_source, SourceText};
use ctxhub_store::queries::symbol_overview::{symbol_overview, OverviewResult, OverviewScope};
use ctxhub_store::queries::symbols::{
    callees_of, callees_of_named, get_symbol, impact, ImpactAnswer, ImpactResult, NamedTarget,
    SymbolAnswer, SymbolResult,
};
use ctxhub_store::reply::{Call, MAX_REPLY_BYTES};
use ctxhub_store::submit::{
    ingest_document, ingest_session_note, DocumentSubmission, IngestStatus, SessionNoteSubmission,
};
use ctxhub_store::Store;
use std::sync::LazyLock;

const SERVICE: &str = "HIS.Server/Service/M02/M02F00720Service.cs";
const LOOP_CS: &str = "namespace Web
{
    public class Loop
    {
        public void Ping()
        {
            Pong();
        }

        public void Pong()
        {
            Ping();
        }
    }
}
";

struct Indexes {
    v1: IndexJson,
    v2: IndexJson,
    web: IndexJson,
}

/// fixture, branch main, repo his-server (v1); the next commit with the Save() body changed (v2); repo his-web, branch develop only, Ping <-> Pong cycle.
static INDEXES: LazyLock<Indexes> = LazyLock::new(|| {
    let main = tempfile::tempdir().unwrap();
    copy_dir(&fixtures().join("mini-his"), main.path());
    init_repo_on(main.path(), "his-server", "main", "feat(M02F00720): kê đơn");
    let v1 = index_dir(main.path());
    let service = main.path().join(SERVICE);
    let text = std::fs::read_to_string(&service).unwrap();
    std::fs::write(
        &service,
        text.replace("_db.Add(entity);", "_db.Add(entity); // v2"),
    )
    .unwrap();
    git(main.path(), &["commit", "-q", "-am", "fix(M02F00720): v2"]);
    let v2 = index_dir(main.path());

    let web_dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(web_dir.path().join("Web")).unwrap();
    std::fs::write(web_dir.path().join("Web/Loop.cs"), LOOP_CS).unwrap();
    init_repo_on(web_dir.path(), "his-web", "develop", "chore: loop");
    Indexes {
        v1,
        v2,
        web: index_dir(web_dir.path()),
    }
});

struct Hub {
    store: Store,
    dir: tempfile::TempDir,
    code_sub: i64,
    note_sub: i64,
}

fn spec_bytes() -> Vec<u8> {
    std::fs::read(fixtures().join("docs/spec.md")).unwrap()
}

fn build_hub() -> Hub {
    let ix = &*INDEXES;
    let store = store_with_projects(&[(1, "his"), (2, "empty")]);
    let dir = tempfile::tempdir().unwrap();
    let dev1 = new_user(&store, "dev1", Role::Dev);
    let dev2 = new_user(&store, "dev2", Role::Dev);
    let ba1 = new_user(&store, "ba1", Role::Ba);
    // the v1 repo declares the MedViet feature codes its data carries
    enroll_his(&store, &dev1, "his", &ix.v1.repo);
    let code_sub = submit(
        &store,
        dir.path(),
        &dev1,
        "his",
        &ix.v1,
        "Thêm kê đơn M02F00720",
    )
    .unwrap()
    .id;
    submit(&store, dir.path(), &dev2, "his", &ix.web, "Vòng lặp").unwrap();
    ingest_document(
        &store,
        dir.path(),
        &DocumentSubmission {
            user_id: ba1.id,
            project: "his",
            filename: "spec.md",
            bytes: &spec_bytes(),
            note: None,
        },
    )
    .unwrap();
    let note_sub = ingest_session_note(
        &store,
        dir.path(),
        &SessionNoteSubmission {
            user_id: dev1.id,
            project: "his",
            repo: &ix.v1.repo,
            branch: "main",
            commit: &ix.v1.commit,
            text: "Đã sửa M02F00720Service.Save để lưu Frequency",
        },
    )
    .unwrap();
    Hub {
        store,
        dir,
        code_sub,
        note_sub,
    }
}

static HUB: LazyLock<Hub> = LazyLock::new(build_hub);

fn opts<'a>(project: &'a str) -> SearchOptions<'a> {
    SearchOptions {
        project: Some(project),
        ..SearchOptions::default()
    }
}

fn hits(store: &Store, q: &str, o: &SearchOptions) -> Answer<Vec<SearchHit>> {
    store.read(|c| search(c, q, o)).unwrap()
}

fn expect_hits(a: Answer<Vec<SearchHit>>) -> Vec<SearchHit> {
    a.found().expect("expected results")
}

fn expect_empty<T: std::fmt::Debug>(a: Answer<T>, reason: &str) {
    assert_eq!(a.reason(), Some(reason), "{a:?}");
}

fn qualified(container: &Option<String>, name: &str) -> String {
    container
        .as_ref()
        .map_or(name.to_string(), |c| format!("{c}.{name}"))
}

fn one_symbol(store: &Store, name: &str) -> SymbolAnswer {
    match store.read(|c| get_symbol(c, "his", name, None)).unwrap() {
        SymbolResult::One(a) => *a,
        other => panic!("expected one symbol, got {other:?}"),
    }
}

fn impact_of(store: &Store, target: &str, depth: usize) -> ImpactAnswer {
    match store
        .read(|c| impact(c, "his", target, None, depth))
        .unwrap()
    {
        ImpactResult::Found(a) => a,
        ImpactResult::Empty(e) => panic!("expected impact: {e:?}"),
    }
}

fn text_of(a: Answer<SourceText>) -> SourceText {
    a.found().expect("expected text")
}

fn source_text(h: &Hub, src: &Source) -> Answer<SourceText> {
    h.store.read(|c| get_source(c, h.dir.path(), src)).unwrap()
}

mod search_cases {
    use super::*;

    #[test]
    fn vietnamese_phrase_a_doc_chunk_comes_first_every_item_cites_a_source() {
        let r = expect_hits(hits(&HUB.store, "chỉ định thuốc", &opts("his")));
        assert_eq!(r[0].kind, SearchKind::Doc);
        assert!(r.iter().all(|x| x.source.submission_id > 0));
    }

    #[test]
    fn without_diacritics_still_finds_the_doc() {
        let r = expect_hits(hits(&HUB.store, "chi dinh thuoc", &opts("his")));
        assert!(r.iter().any(|x| x.kind == SearchKind::Doc));
    }

    #[test]
    fn lower_case_feature_code_finds_the_feature_boosted_by_10() {
        let r = expect_hits(hits(&HUB.store, "m02f00720", &opts("his")));
        let feature = r
            .iter()
            .find(|x| x.kind == SearchKind::Feature)
            .expect("a feature hit");
        assert!(feature.title.contains("M02F00720"));
        assert!(feature.score > 10.0, "{}", feature.score);
        let v1 = &INDEXES.v1;
        assert_eq!(feature.source.submission_id, HUB.code_sub);
        assert_eq!(feature.source.repo.as_deref(), Some(v1.repo.as_str()));
        assert_eq!(feature.source.branch.as_deref(), Some("main"));
        assert_eq!(feature.source.commit.as_deref(), Some(v1.commit.as_str()));
        assert_eq!(feature.source.kind, SourceKind::Code);
    }

    /// Regression: the symbol match reads name and text only (as Bun's symbols_fts: name, signature, body), so a member of a class named after a feature
    /// code does not match that code through its qualified name.
    #[test]
    fn a_member_of_a_class_named_after_a_feature_code_does_not_match_the_code_through_its_qualified_name(
    ) {
        let o = SearchOptions {
            kinds: vec![SearchKind::Symbol],
            ..opts("his")
        };
        let r = expect_hits(hits(&HUB.store, "M02F00720", &o));
        let titles: Vec<&str> = r.iter().map(|x| x.title.as_str()).collect();
        assert!(titles.contains(&"M02F00720Commands"), "{titles:?}");
        for member in [
            "M02F00720Commands.CUPrescription",
            "M02F00720Commands.GetPrescription",
            "M02F00720Controller.CUPrescription",
        ] {
            assert!(!titles.contains(&member), "{member} in {titles:?}");
        }
    }

    #[test]
    fn no_match_no_usable_tokens_unknown_project() {
        expect_empty(
            hits(&HUB.store, "zzzz", &SearchOptions::default()),
            "no_match",
        );
        expect_empty(
            hits(&HUB.store, "  \" \"\"  ", &SearchOptions::default()),
            "no_match",
        );
        expect_empty(
            hits(&HUB.store, "thuốc", &opts("nope")),
            "project_not_found",
        );
    }

    #[test]
    fn quotes_inside_the_query_do_not_break_fts() {
        let r = hits(&HUB.store, "chỉ \"định\" thu\"ốc", &opts("his"));
        assert!(r.found().is_some());
    }

    #[test]
    fn kinds_restrict_results_limit_caps_them() {
        let o = |kinds: Vec<SearchKind>| SearchOptions {
            project: Some("his"),
            kinds,
            ..SearchOptions::default()
        };
        let commits = expect_hits(hits(&HUB.store, "M02F00720", &o(vec![SearchKind::Commit])));
        assert!(commits
            .iter()
            .all(|x| x.kind == SearchKind::Commit && x.source.kind == SourceKind::Commit));
        let notes = expect_hits(hits(&HUB.store, "Frequency", &o(vec![SearchKind::Note])));
        assert!(notes.iter().any(|x| x.source.submission_id == HUB.note_sub));
        let one = hits(
            &HUB.store,
            "M02F00720",
            &SearchOptions {
                project: Some("his"),
                limit: Some(1),
                ..SearchOptions::default()
            },
        );
        assert_eq!(one.found().map_or(0, |v| v.len()), 1);
    }

    #[test]
    fn a_limit_above_the_cap_is_brought_down_to_the_cap_so_one_search_cannot_flood_the_agent() {
        assert_eq!(search_limit(None), 20);
        assert_eq!(search_limit(Some(5)), 5);
        assert_eq!(search_limit(Some(100)), SEARCH_MAX);
        assert_eq!(SEARCH_MAX, 20);
        let many = hits(
            &HUB.store,
            "a e i o u n t M02F00720 thuốc",
            &SearchOptions {
                limit: Some(1000),
                ..SearchOptions::default()
            },
        );
        assert!(many.found().map_or(0, |v| v.len()) <= SEARCH_MAX);
    }
}

mod feature_cases {
    use super::*;

    fn feature(store: &Store, project: &str, code: &str) -> Answer<FeatureFull> {
        store.read(|c| get_feature(c, project, code, None)).unwrap()
    }

    #[test]
    fn m02f00720_endpoints_and_docs_every_element_has_a_source() {
        let r = feature(&HUB.store, "his", "M02F00720")
            .found()
            .expect("expected feature");
        assert_eq!(r.feature.code, "M02F00720");
        assert!(!r.endpoints.is_empty());
        assert!(!r.docs.is_empty());
        let ok = |s: &Source| s.submission_id > 0;
        assert!(
            r.endpoints.iter().all(|x| ok(&x.source))
                && r.handlers.iter().all(|x| ok(&x.source))
                && r.services.iter().all(|x| ok(&x.source))
        );
        assert!(
            r.entities.iter().all(|x| ok(&x.source))
                && r.migrations.iter().all(|x| ok(&x.source))
                && r.tests.iter().all(|x| ok(&x.source))
        );
        assert!(
            r.reports.iter().all(|x| ok(&x.source))
                && r.docs.iter().all(|x| ok(&x.source))
                && r.commits.iter().all(|x| ok(&x.source))
        );
        assert!(r.sources.iter().all(ok));
        assert_eq!(r.endpoints[0].repo, INDEXES.v1.repo);
        assert_eq!(r.endpoints[0].branch, "main");
    }

    #[test]
    fn lower_case_code_is_accepted() {
        assert!(feature(&HUB.store, "his", "m02f00720").found().is_some());
    }

    #[test]
    fn unknown_feature_project_without_code_index_unknown_project() {
        expect_empty(feature(&HUB.store, "his", "X99F00000"), "feature_not_found");
        expect_empty(feature(&HUB.store, "empty", "M02F00720"), "no_index");
        expect_empty(
            feature(&HUB.store, "nope", "M02F00720"),
            "project_not_found",
        );
    }
}

mod symbol_cases {
    use super::*;

    #[test]
    fn two_symbols_named_cuprescription_ambiguous_with_candidates() {
        let SymbolResult::Ambiguous(a) = HUB
            .store
            .read(|c| get_symbol(c, "his", "CUPrescription", None))
            .unwrap()
        else {
            panic!("expected ambiguous")
        };
        assert_eq!(a.reason, "ambiguous");
        let mut names: Vec<String> = a
            .candidates
            .iter()
            .map(|s| qualified(&s.container, &s.name))
            .collect();
        names.sort();
        assert_eq!(
            names,
            [
                "M02F00720Commands.CUPrescription",
                "M02F00720Controller.CUPrescription"
            ]
        );
        assert!(a.candidates.iter().all(|x| x.source.submission_id > 0));
    }

    #[test]
    fn cuprescription_request_callers_contain_the_controller_method() {
        let r = one_symbol(&HUB.store, "M02F00720Commands.CUPrescription");
        assert!(r
            .callers
            .iter()
            .any(|s| qualified(&s.container, &s.name) == "M02F00720Controller.CUPrescription"));
        assert_eq!(r.feature.as_deref(), Some("M02F00720"));
        assert_eq!(r.source.submission_id, HUB.code_sub);
        assert_eq!(r.source.kind, SourceKind::Code);
        assert_eq!(r.source.line, r.symbol.source.line);
    }

    #[test]
    fn class_method_callers_and_callees() {
        let r = one_symbol(&HUB.store, "CUPrescriptionHandler.Handle");
        let mut callees: Vec<String> = r
            .callees
            .iter()
            .map(|s| qualified(&s.container, &s.name))
            .collect();
        callees.sort();
        assert_eq!(callees, ["IM02F00720Service.Save", "M02F00720Service.Save"]);
    }

    #[test]
    fn repo_without_the_default_branch_falls_back_to_its_latest_branch_labelled() {
        let r = one_symbol(&HUB.store, "Loop.Ping");
        assert_eq!(
            (r.symbol.repo.as_str(), r.symbol.branch.as_str()),
            (INDEXES.web.repo.as_str(), "develop")
        );
        assert_eq!(
            (r.source.repo.as_deref(), r.source.branch.as_deref()),
            (Some(INDEXES.web.repo.as_str()), Some("develop"))
        );
    }

    #[test]
    fn unknown_symbol_project_without_index() {
        let get = |p: &str, n: &str| HUB.store.read(|c| get_symbol(c, p, n, None)).unwrap();
        assert!(
            matches!(get("his", "Nope"), SymbolResult::Empty(e) if e.reason == "symbol_not_found")
        );
        assert!(matches!(get("empty", "Ping"), SymbolResult::Empty(e) if e.reason == "no_index"));
    }
}

mod impact_cases {
    use super::*;

    fn names(l: &ctxhub_store::queries::symbols::ImpactLevel) -> Vec<String> {
        l.symbols
            .iter()
            .map(|s| qualified(&s.container, &s.name))
            .collect()
    }

    #[test]
    fn m02f00720service_level_0_holds_its_members_callers_follow() {
        let r = impact_of(&HUB.store, "M02F00720Service", 3);
        assert_eq!(r.resolution, "by-name");
        assert!(!r.levels[0].symbols.is_empty());
        assert!(r.levels[0].features.contains(&"M02F00720".to_string()));
        assert!(names(&r.levels[1])
            .contains(&"M02F00720Commands.CUPrescriptionHandler.Handle".to_string()));
    }

    #[test]
    fn controller_method_lists_its_endpoint() {
        let r = impact_of(&HUB.store, "M02F00720Controller.CUPrescription", 3);
        assert_eq!(
            r.levels[0]
                .endpoints
                .iter()
                .map(|e| e.route.as_str())
                .collect::<Vec<_>>(),
            ["api/M02F00720/CUPrescription"]
        );
        assert!(r.levels[0]
            .endpoints
            .iter()
            .all(|e| e.source.submission_id > 0));
    }

    #[test]
    fn crosses_mediatr_service_and_its_interface_reach_the_controller_endpoint() {
        for target in ["M02F00720Service", "IM02F00720Service"] {
            let r = impact_of(&HUB.store, target, 3);
            let endpoints: Vec<String> = r
                .levels
                .iter()
                .flat_map(|l| {
                    l.endpoints
                        .iter()
                        .map(|e| format!("{} {}", e.verb, e.route))
                })
                .collect();
            assert!(
                endpoints.contains(&"POST api/M02F00720/CUPrescription".to_string()),
                "{target}: {endpoints:?}"
            );
            let symbols: Vec<String> = r.levels.iter().flat_map(names).collect();
            assert!(
                symbols.contains(&"M02F00720Controller.CUPrescription".to_string()),
                "{target}"
            );
        }
    }

    #[test]
    fn a_call_cycle_terminates() {
        let r = impact_of(&HUB.store, "Ping", 10);
        let levels: Vec<Vec<&str>> = r
            .levels
            .iter()
            .map(|l| l.symbols.iter().map(|s| s.name.as_str()).collect())
            .collect();
        assert_eq!(levels, [vec!["Ping"], vec!["Pong"]]);
    }

    #[test]
    fn unknown_target() {
        assert!(
            matches!(HUB.store.read(|c| impact(c, "his", "Nope", None, 3)).unwrap(), ImpactResult::Empty(e) if e.reason == "symbol_not_found")
        );
    }
}

mod timeline_cases {
    use super::*;

    fn tl(project: &str, f: TimelineFilter) -> Answer<ctxhub_store::queries::history::Timeline> {
        HUB.store.read(|c| timeline(c, project, &f)).unwrap()
    }

    #[test]
    fn dev1_has_2_submissions_newest_first_with_summary_and_features() {
        let r = tl(
            "his",
            TimelineFilter {
                author: Some("dev1".into()),
                ..TimelineFilter::default()
            },
        )
        .found()
        .expect("expected timeline");
        assert_eq!(r.submissions.len(), 2);
        assert_eq!(
            r.submissions
                .iter()
                .map(|s| s.kind.as_str())
                .collect::<Vec<_>>(),
            ["session-note", "code-index"]
        );
        assert!(r.submissions[0].summary.contains("Frequency"));
        assert_eq!(r.submissions[0].features, ["M02F00720"]);
        assert!(r.submissions.iter().all(|s| s.source.submission_id > 0));
    }

    #[test]
    fn git_author_matches_case_insensitively_by_substring() {
        let r = tl(
            "his",
            TimelineFilter {
                author: Some("test".into()),
                ..TimelineFilter::default()
            },
        )
        .found()
        .expect("expected timeline");
        assert!(r.submissions.is_empty());
        assert!(!r.commits.is_empty());
        assert!(r.commits.iter().all(|c| c.source.submission_id > 0));
    }

    #[test]
    fn feature_and_since_filters() {
        let r = tl(
            "his",
            TimelineFilter {
                feature: Some("m02f00720".into()),
                ..TimelineFilter::default()
            },
        )
        .found()
        .expect("expected timeline");
        let mut kinds: Vec<&str> = r.submissions.iter().map(|s| s.kind.as_str()).collect();
        kinds.sort();
        assert_eq!(kinds, ["code-index", "document", "session-note"]);
        assert!(r
            .commits
            .iter()
            .all(|c| c.features.contains(&"M02F00720".to_string())));
        expect_empty(
            tl(
                "his",
                TimelineFilter {
                    since: Some("2999-01-01".into()),
                    ..TimelineFilter::default()
                },
            ),
            "no_match",
        );
        expect_empty(tl("nope", TimelineFilter::default()), "project_not_found");
    }

    #[test]
    fn since_today_midnight_utc_keeps_todays_submissions_and_commits_garbage_is_invalid_since() {
        let today: String = HUB
            .store
            .read(|c| Ok(c.query_row("SELECT strftime('%Y-%m-%d', 'now')", [], |r| r.get(0))?))
            .unwrap();
        let r = tl(
            "his",
            TimelineFilter {
                since: Some(format!("{today}T00:00:00Z")),
                ..TimelineFilter::default()
            },
        )
        .found()
        .expect("expected timeline");
        assert_eq!(r.submissions.len(), 4);
        assert!(!r.commits.is_empty());
        let err = HUB
            .store
            .read(|c| {
                timeline(
                    c,
                    "his",
                    &TimelineFilter {
                        since: Some("hôm qua".into()),
                        ..TimelineFilter::default()
                    },
                )
            })
            .unwrap_err();
        let http = err
            .downcast_ref::<ctxhub_store::auth::HttpError>()
            .expect("an HttpError");
        assert_eq!((http.status, http.message.as_str()), (422, "invalid_since"));
    }
}

#[test]
fn list_projects_repos_with_commit_submitter_divergent_warnings() {
    let projects = HUB.store.read(list_projects).unwrap();
    let his = projects.iter().find(|p| p.slug == "his").unwrap();
    let mut repos: Vec<String> = his
        .repos
        .iter()
        .map(|r| format!("{}@{}", r.repo, r.branch))
        .collect();
    repos.sort();
    let mut want = vec![
        format!("{}@main", INDEXES.v1.repo),
        format!("{}@develop", INDEXES.web.repo),
    ];
    want.sort();
    assert_eq!(repos, want);
    let r = his
        .repos
        .iter()
        .find(|r| r.repo == INDEXES.v1.repo)
        .unwrap();
    assert_eq!(
        (
            r.commit.as_str(),
            r.submitter.as_deref(),
            r.divergent,
            r.submission_id
        ),
        (
            INDEXES.v1.commit.as_str(),
            Some("dev1"),
            false,
            HUB.code_sub
        )
    );
    assert_eq!(r.warnings, serde_json::json!(0));
    assert_eq!(
        r.source,
        Source {
            submission_id: HUB.code_sub,
            repo: Some(INDEXES.v1.repo.clone()),
            branch: Some("main".into()),
            commit: Some(INDEXES.v1.commit.clone()),
            file: "summary.md".into(),
            line: Some(1),
            end_line: None,
            kind: SourceKind::Note
        }
    );
    assert!(his.repos.iter().all(|r| r.source.submission_id > 0));
    assert!(projects
        .iter()
        .find(|p| p.slug == "empty")
        .unwrap()
        .repos
        .is_empty());
}

#[test]
fn list_features_counts_module_and_query_filters() {
    let list = |module: Option<&str>, query: Option<&str>, project: &str| {
        HUB.store
            .read(|c| list_features(c, project, module, query, None))
            .unwrap()
    };
    let all = list(None, None, "his").found().expect("expected features");
    let m02 = all.iter().find(|f| f.code == "M02F00720").unwrap();
    assert_eq!(
        (
            m02.counts.endpoints,
            m02.counts.handlers,
            m02.counts.entities
        ),
        (2, 2, 1)
    );
    assert!(m02.counts.docs >= 1);
    assert!(all.iter().all(|f| f.source.submission_id > 0));
    // the module of a feature named by a code is the folder it sits in; a lone controller is the feature its file name codes
    let m02_module = list(Some("m02"), None, "his")
        .found()
        .map(|v| v.into_iter().map(|f| f.code).collect::<Vec<_>>())
        .unwrap_or_default();
    assert_eq!(
        m02_module,
        ["M02F00720"],
        "{:?}",
        all.iter().map(|f| (&f.code, &f.module)).collect::<Vec<_>>()
    );
    let iam = list(Some("IAM"), None, "his")
        .found()
        .map(|v| v.into_iter().map(|f| f.code).collect::<Vec<_>>())
        .unwrap_or_default();
    assert_eq!(iam, ["IAMF40030"]);
    let by_name = list(None, Some("chi dinh"), "his")
        .found()
        .map(|v| v.into_iter().map(|f| f.code).collect::<Vec<_>>())
        .unwrap_or_default();
    assert_eq!(by_name, ["M02F00720"]);
    expect_empty(list(None, Some("zzzz"), "his"), "no_match");
    expect_empty(list(None, None, "empty"), "no_index");
}

mod source_cases {
    use super::*;

    #[test]
    fn code_the_symbol_body_at_file_line() {
        let r = one_symbol(&HUB.store, "M02F00720Service.Save");
        let src = text_of(source_text(&HUB, &r.source));
        assert!(src.text.contains("_db.Add(entity);"));
        assert_eq!(
            (src.meta.source.submission_id, src.meta.current),
            (HUB.code_sub, true)
        );
    }

    #[test]
    fn doc_and_note_the_chunk_text() {
        let docs = expect_hits(hits(
            &HUB.store,
            "cảnh báo tương tác",
            &SearchOptions {
                project: Some("his"),
                kinds: vec![SearchKind::Doc],
                ..SearchOptions::default()
            },
        ));
        let doc = text_of(source_text(&HUB, &docs[0].source));
        assert!(doc.text.contains("cảnh báo tương tác"));
        let note = text_of(source_text(
            &HUB,
            &Source {
                submission_id: HUB.note_sub,
                repo: None,
                branch: None,
                commit: None,
                file: "note.md".into(),
                line: Some(1),
                end_line: None,
                kind: SourceKind::Note,
            },
        ));
        assert!(note.text.contains("Frequency"));
    }

    #[test]
    fn commit_message_and_files() {
        let commits = expect_hits(hits(
            &HUB.store,
            "kê đơn",
            &SearchOptions {
                project: Some("his"),
                kinds: vec![SearchKind::Commit],
                ..SearchOptions::default()
            },
        ));
        let src = text_of(source_text(&HUB, &commits[0].source));
        assert!(src.text.contains("feat(M02F00720): kê đơn"));
        assert!(src.text.contains(SERVICE));
    }

    #[test]
    fn report_and_test_files_resolve_to_their_path_and_row() {
        let at = |file: &str| Source {
            submission_id: HUB.code_sub,
            repo: Some(INDEXES.v1.repo.clone()),
            branch: Some("main".into()),
            commit: Some(INDEXES.v1.commit.clone()),
            file: file.into(),
            line: None,
            end_line: None,
            kind: SourceKind::Code,
        };
        let report = text_of(source_text(&HUB, &at("REPORT/R04R90001.repx")));
        assert_eq!(report.text, "REPORT/R04R90001.repx");
        let row = report.meta.row.unwrap();
        assert_eq!(
            (row["code"].as_str(), row["file"].as_str()),
            (Some("R04R90001"), Some("REPORT/R04R90001.repx"))
        );
        let test_file = text_of(source_text(&HUB, &at("HIS.Tests/M02/PrescriptionTests.cs")));
        let row = test_file.meta.row.unwrap();
        assert_eq!(
            (row["file"].as_str(), row["module"].as_str()),
            (Some("HIS.Tests/M02/PrescriptionTests.cs"), Some("M02"))
        );
    }

    #[test]
    fn unknown_submission() {
        expect_empty(
            source_text(
                &HUB,
                &Source {
                    submission_id: 9999,
                    repo: None,
                    branch: None,
                    commit: None,
                    file: "x".into(),
                    line: None,
                    end_line: None,
                    kind: SourceKind::Code,
                },
            ),
            "no_match",
        );
    }
}

#[test]
fn log_tool_records_one_row() {
    let s = store_with_projects(&[]);
    let user = new_user(&s, "ba1", Role::Ba);
    s.write(|c| {
        log_tool(
            c,
            user.id,
            "search",
            &serde_json::json!({ "query": "thuốc" }),
            3,
        )
    })
    .unwrap();
    let rows: Vec<(String, String, i64)> = s
        .read(|c| {
            let mut q = c.prepare("SELECT tool, args_json, result_count FROM tool_log")?;
            let rows = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        })
        .unwrap();
    assert_eq!(
        rows,
        [("search".to_string(), "{\"query\":\"thuốc\"}".to_string(), 3)]
    );
}

#[test]
fn old_submission_is_read_from_its_payload_until_pruned() {
    let ix = &*INDEXES;
    let s = store_with_projects(&[(1, "his")]);
    let dir = tempfile::tempdir().unwrap();
    let dev1 = new_user(&s, "dev1", Role::Dev);
    let send = |idx: &IndexJson| submit(&s, dir.path(), &dev1, "his", idx, "s").unwrap();
    let first = send(&ix.v1).id;
    let before = match s
        .read(|c| get_symbol(c, "his", "M02F00720Service.Save", None))
        .unwrap()
    {
        SymbolResult::One(a) => *a,
        other => panic!("{other:?}"),
    };
    let repo_docs = expect_hits(hits(
        &s,
        "bác sĩ nội trú",
        &SearchOptions {
            project: Some("his"),
            kinds: vec![SearchKind::Doc],
            ..SearchOptions::default()
        },
    ));
    assert_eq!(repo_docs[0].source.submission_id, first);

    assert_eq!(send(&ix.v2).status, IngestStatus::Replaced);
    let read = |src: &Source| s.read(|c| get_source(c, dir.path(), src)).unwrap();
    let old = text_of(read(&before.source));
    assert!(old.text.contains("_db.Add(entity);"));
    assert!(!old.text.contains("// v2"));
    assert_eq!(
        (old.meta.source.submission_id, old.meta.current),
        (first, false)
    );
    let old_doc = text_of(read(&repo_docs[0].source));
    assert!(old_doc.text.contains("nội trú"));
    let now = match s
        .read(|c| get_symbol(c, "his", "M02F00720Service.Save", None))
        .unwrap()
    {
        SymbolResult::One(a) => *a,
        other => panic!("{other:?}"),
    };
    assert!(text_of(read(&now.source)).text.contains("// v2"));

    for _ in 0..20 {
        send(&ix.v2);
    }
    expect_empty(read(&before.source), "source_pruned");
}

fn loc(file: &str, line: u32) -> Loc {
    Loc {
        file: file.into(),
        line,
        end_line: None,
    }
}

fn syn_hub(idx: &IndexJson) -> (Store, tempfile::TempDir) {
    let s = store_with_projects(&[(1, "syn")]);
    let dir = tempfile::tempdir().unwrap();
    let dev1 = new_user(&s, "dev1", Role::Dev);
    submit(&s, dir.path(), &dev1, "syn", idx, "s").unwrap();
    (s, dir)
}

fn sym(
    id: &str,
    name: &str,
    container: &str,
    body: &str,
    feature: Option<&str>,
    file: &str,
    line: u32,
) -> Symbol {
    Symbol {
        id: id.into(),
        kind: "method".into(),
        name: name.into(),
        container: Some(container.into()),
        signature: "void Run()".into(),
        body: Some(body.into()),
        attributes: vec![],
        attr_args: None,
        feature: feature.map(Into::into),
        module: None,
        loc: loc(file, line),
    }
}

/// The timing bounds are the TS ones in a release build; a debug build gets ten times the room.
fn budget_ms(release: u128) -> u128 {
    if cfg!(debug_assertions) {
        release * 10
    } else {
        release
    }
}

#[test]
fn entity_linkage_whole_word_match_order_is_not_linked_from_a_body_that_only_says_orderby() {
    let mut idx = synthetic_index();
    idx.features = vec![Feature {
        code: "A01F00001".into(),
        module: "A01".into(),
        name: None,
        files: vec!["a.cs".into()],
    }];
    idx.entities = vec![
        Entity {
            table: "Order".into(),
            module: "A01".into(),
            props: vec![],
            loc: loc("Order.cs", 1),
        },
        Entity {
            table: "Prescription".into(),
            module: "A01".into(),
            props: vec![],
            loc: loc("Prescription.cs", 1),
        },
    ];
    idx.migrations = vec![
        Migration {
            date: "20260101".into(),
            feature: None,
            module: None,
            name: "orderby".into(),
            statements: vec!["ALTER TABLE OrderBy ADD X INT".into()],
            loc: loc("1.sql", 1),
        },
        Migration {
            date: "20260102".into(),
            feature: None,
            module: None,
            name: "rx".into(),
            statements: vec!["ALTER TABLE Prescription ADD X INT".into()],
            loc: loc("2.sql", 1),
        },
    ];
    idx.symbols = vec![sym(
        "a.cs#A.Run",
        "Run",
        "A",
        "{ rows.OrderBy(x => x.Id); db.Add(new Prescription()); }",
        Some("A01F00001"),
        "a.cs",
        1,
    )];
    let (s, _dir) = syn_hub(&idx);
    let r = s
        .read(|c| get_feature(c, "syn", "A01F00001", None))
        .unwrap()
        .found()
        .expect("expected feature");
    assert_eq!(
        r.entities
            .iter()
            .map(|e| e.table.as_str())
            .collect::<Vec<_>>(),
        ["Prescription"]
    );
    assert_eq!(
        r.migrations
            .iter()
            .map(|m| m.name.as_str())
            .collect::<Vec<_>>(),
        ["rx"]
    );
    let list = s
        .read(|c| list_features(c, "syn", None, None, None))
        .unwrap()
        .found()
        .unwrap();
    assert_eq!(list[0].counts.entities, 1);
}

#[test]
fn scale_300_features_300_entities_20000_symbols() {
    let code = |i: usize| format!("M01F{i:05}");
    let (f, e, n) = (300usize, 300usize, 20_000usize);
    let mut idx = synthetic_index();
    idx.features = (0..f)
        .map(|i| Feature {
            code: code(i),
            module: "M01".into(),
            name: Some(format!("Chức năng {i}")),
            files: vec![format!("f{i}.cs")],
        })
        .collect();
    idx.entities = (0..e)
        .map(|i| Entity {
            table: format!("Tbl{i}"),
            module: "M01".into(),
            props: vec![],
            loc: loc(&format!("e{i}.cs"), 1),
        })
        .collect();
    idx.symbols = (0..n)
        .map(|i| {
            let tables: Vec<String> = (0..1 + i % 3)
                .map(|k| format!("Tbl{}", (i * 7 + k * 31) % e))
                .collect();
            let body = format!(
                "{{ {} }}",
                tables
                    .iter()
                    .map(|t| format!("db.Set<{t}>().Add(x);"))
                    .collect::<Vec<_>>()
                    .join(" ")
            );
            sym(
                &format!("s{i}.cs#C{i}.Run"),
                "Run",
                &format!("C{i}"),
                &body,
                Some(&code(i % f)),
                &format!("s{i}.cs"),
                3,
            )
        })
        .collect();
    idx.endpoints = idx
        .features
        .iter()
        .enumerate()
        .map(|(i, ft)| Endpoint {
            verb: "GET".into(),
            route: format!("api/{}/Get", ft.code),
            controller: format!("{}Controller", ft.code),
            method: "Get".into(),
            sends: None,
            feature: ft.code.clone(),
            loc: loc(&format!("f{i}.cs"), 1),
        })
        .collect();
    idx.docs = idx
        .features
        .iter()
        .enumerate()
        .map(|(i, ft)| DocChunk {
            file: format!("docs/{}.md", ft.code),
            heading: ft.code.clone(),
            text: format!("Tài liệu {}", ft.code),
            features: vec![ft.code.clone()],
            loc: loc(&format!("docs/{}.md", ft.code), i as u32 + 1),
        })
        .collect();
    let (s, _dir) = syn_hub(&idx);

    let started = std::time::Instant::now();
    let list = s
        .read(|c| list_features(c, "syn", None, None, None))
        .unwrap()
        .found()
        .expect("expected features");
    let list_ms = started.elapsed().as_millis();
    assert_eq!(list.len(), f);
    assert_eq!((list[0].counts.endpoints, list[0].counts.docs), (1, 1));
    assert!(list[0].counts.entities > 0);

    let started = std::time::Instant::now();
    let one = s
        .read(|c| get_feature(c, "syn", &code(7), None))
        .unwrap()
        .found()
        .expect("expected feature");
    let one_ms = started.elapsed().as_millis();
    assert!(!one.entities.is_empty());
    println!("perf: listFeatures {list_ms} ms, getFeature {one_ms} ms");
    assert!(list_ms < budget_ms(2000), "list_features took {list_ms} ms");
    assert!(one_ms < budget_ms(500), "get_feature took {one_ms} ms");
}

#[test]
fn empty_hub_no_projects_nothing_to_search() {
    let s = store_with_projects(&[]);
    assert!(s.read(list_projects).unwrap().is_empty());
    expect_empty(hits(&s, "thuốc", &SearchOptions::default()), "no_match");
    expect_empty(
        s.read(|c| timeline(c, "his", &TimelineFilter::default()))
            .unwrap(),
        "project_not_found",
    );
}

/// Ranking is bm25 first; the number of incoming edges only breaks a tie.
#[test]
fn centrality_only_breaks_ties() {
    let mut idx = synthetic_index();
    // Same name length, same signature words: the two matches for "thing" score the same; "Thing" alone scores higher.
    let thing = |id: &str, name: &str, body: &str| {
        let mut s = sym(
            &format!("{id}.cs#{name}"),
            name,
            "K",
            body,
            None,
            &format!("{id}.cs"),
            1,
        );
        s.container = None;
        s.signature = "void Run()".into();
        s
    };
    idx.symbols = vec![
        thing("a", "AlphaThing", "x"),
        thing("b", "BetaThing", "x"),
        thing("c", "Thing", "x"),
        thing("d1", "CallerOne", "x"),
        thing("d2", "CallerTwo", "x"),
    ];
    idx.calls = ["d1", "d2"]
        .iter()
        .map(|d| ctxhub_core::format::Call {
            from: format!(
                "{d}.cs#{}",
                if *d == "d1" { "CallerOne" } else { "CallerTwo" }
            ),
            to: "b.cs#BetaThing".into(),
            resolution: "by-name".into(),
        })
        .collect();
    let (s, _dir) = syn_hub(&idx);
    let o = SearchOptions {
        project: Some("syn"),
        kinds: vec![SearchKind::Symbol],
        ..SearchOptions::default()
    };
    let r = expect_hits(hits(&s, "thing", &o));
    let titles: Vec<&str> = r.iter().map(|h| h.title.as_str()).collect();
    let pos = |t: &str| {
        titles
            .iter()
            .position(|x| *x == t)
            .unwrap_or_else(|| panic!("{t} not in {titles:?}"))
    };
    let (alpha, beta) = (r[pos("AlphaThing")].score, r[pos("BetaThing")].score);
    assert!(
        (alpha - beta).abs() < 1e-9,
        "the two scores must tie: {alpha} vs {beta}"
    );
    assert!(
        pos("BetaThing") < pos("AlphaThing"),
        "the node with more incoming edges first: {titles:?}"
    );
    // A better text match still beats a more central node.
    assert!(r[pos("Thing")].score > beta, "{titles:?}");
    assert!(pos("Thing") < pos("BetaThing"), "{titles:?}");
}

mod rest_of_the_surface {
    use super::*;

    fn overview(q: &str) -> OverviewResult {
        HUB.store
            .read(|c| {
                symbol_overview(
                    c,
                    "his",
                    q,
                    &OverviewScope {
                        repo: None,
                        branch: None,
                        head: None,
                    },
                )
            })
            .unwrap()
    }

    #[test]
    fn overview_of_a_symbol_a_file_a_path_line_and_the_empty_cases() {
        let OverviewResult::Overview(o) = overview("M02F00720Service.Save") else {
            panic!("expected an overview")
        };
        assert_eq!(o.target.kind, "symbol");
        assert!(
            o.callers.iter().any(|c| c.name == "Handle"),
            "{:?}",
            o.callers
        );
        assert!(o.impact.risk.is_some());
        let OverviewResult::Overview(f) = overview(SERVICE) else {
            panic!("expected a file overview")
        };
        assert_eq!((f.target.kind, f.target.file.as_str()), ("file", SERVICE));
        assert!(!f.impacts.is_empty() && f.impacts.len() <= 3);
        let line = o.target.line.unwrap();
        let OverviewResult::Overview(at) = overview(&format!("{SERVICE}:{line}")) else {
            panic!("expected a path:line overview")
        };
        assert_eq!(at.target.name, o.target.name);
        assert!(
            matches!(overview("CUPrescription"), OverviewResult::Ambiguous(a) if a.candidates.len() == 2)
        );
        assert!(
            matches!(overview(&format!("{SERVICE}:1")), OverviewResult::Empty(e) if e.reason == "no_symbol_at_line")
        );
        assert!(
            matches!(overview("Nope/Missing.cs:3"), OverviewResult::Empty(e) if e.reason == "file_not_found")
        );
        assert!(
            matches!(overview("Nope"), OverviewResult::Empty(e) if e.reason == "symbol_not_found")
        );
    }

    #[test]
    fn callees_of_and_callees_of_named_read_the_calls_edges() {
        let handler = one_symbol(&HUB.store, "CUPrescriptionHandler.Handle");
        let picked = HUB
            .store
            .read(|c| callees_of(c, "his", &handler.symbol))
            .unwrap();
        assert_eq!(picked.len(), 2);
        let (callees, skipped) = HUB
            .store
            .read(|c| {
                callees_of_named(
                    c,
                    "his",
                    &[
                        NamedTarget {
                            name: "CUPrescriptionHandler.Handle",
                            repo: "",
                            file: "",
                        },
                        NamedTarget {
                            name: "CUPrescription",
                            repo: "",
                            file: "",
                        },
                        NamedTarget {
                            name: "Nope",
                            repo: "",
                            file: "",
                        },
                    ],
                    None,
                )
            })
            .unwrap();
        assert_eq!((callees.len(), skipped), (2, 1));
    }

    #[test]
    fn feature_summary_and_sections() {
        let s = HUB
            .store
            .read(|c| feature_summary(c, "his", "M02F00720", None))
            .unwrap()
            .found()
            .unwrap();
        assert_eq!(s.feature.code, "M02F00720");
        assert_eq!(s.endpoints.len(), 2);
        assert!(s.sections.contains(&"endpoints") && s.sections.contains(&"docs"));
        for section in FEATURE_SECTIONS {
            let rows = HUB
                .store
                .read(|c| feature_section(c, "his", "M02F00720", section, None))
                .unwrap()
                .found()
                .unwrap();
            assert_eq!(!rows.is_empty(), s.sections.contains(&section), "{section}");
            assert!(rows
                .iter()
                .all(|r| !r.at.is_empty() && !r.reference.is_empty()));
        }
    }
}

/// The search() cases of tests/server-memory-ingest.test.ts (the data-level cases of that file are in memory_ingest.rs).
mod memory_ingest_search {
    use super::*;

    struct Web {
        web: IndexJson,
        /// Same repo, next commit: src/cart/total.test.ts removed.
        web2: IndexJson,
    }

    static WEB: LazyLock<Web> = LazyLock::new(|| {
        let dir = tempfile::tempdir().unwrap();
        copy_dir(&fixtures().join("mini-web"), dir.path());
        std::fs::write(
            dir.path().join("ctxhub.json"),
            r#"{"conventions":"generic"}"#,
        )
        .unwrap();
        init_repo(dir.path(), "mini-web", "chore: import", Some("ctxhub.json")); // config stays untracked: the file list is the fixture's 5
        let web = index_dir(dir.path());
        std::fs::remove_file(dir.path().join("src/cart/total.test.ts")).unwrap();
        git(dir.path(), &["commit", "-q", "-am", "chore: drop test"]);
        Web {
            web,
            web2: index_dir(dir.path()),
        }
    });

    struct P {
        store: Store,
        dir: tempfile::TempDir,
        user: ctxhub_store::auth::User,
    }

    fn p() -> P {
        let store = store_with_projects(&[(1, "p")]);
        let user = new_user(&store, "hai", Role::Dev);
        P {
            store,
            dir: tempfile::tempdir().unwrap(),
            user,
        }
    }

    impl P {
        fn ingest(&self, idx: &IndexJson) -> IngestStatus {
            submit(
                &self.store,
                self.dir.path(),
                &self.user,
                "p",
                idx,
                "Tóm tắt",
            )
            .unwrap()
            .status
        }
    }

    #[test]
    fn search_finds_a_symbol_by_part_of_its_name() {
        let p = p();
        p.ingest(&INDEXES.v1);
        let found = hits(&p.store, "F00720Serv", &opts("p"))
            .found()
            .unwrap_or_default();
        assert!(
            found
                .iter()
                .any(|h| h.kind == SearchKind::Symbol && h.title.contains("M02F00720Service")),
            "{:?}",
            found.iter().map(|h| &h.title).collect::<Vec<_>>()
        );
    }

    #[test]
    fn search_finds_a_file_by_part_of_its_path() {
        let p = p();
        let web = &WEB.web;
        p.ingest(web);
        let found: Vec<SearchHit> = hits(&p.store, "cart/tot", &opts("p"))
            .found()
            .unwrap_or_default()
            .into_iter()
            .filter(|h| h.kind == SearchKind::File)
            .collect();
        let total = found
            .iter()
            .find(|h| h.source.file == "src/cart/total.ts")
            .expect("src/cart/total.ts");
        assert_eq!(total.source.repo.as_deref(), Some(web.repo.as_str()));
        assert_eq!(total.source.branch.as_deref(), Some("main"));
        assert_eq!(total.source.commit.as_deref(), Some(web.commit.as_str()));
    }

    #[test]
    fn replacing_an_index_replaces_its_files_and_paths() {
        let p = p();
        let files = |extra: &str| {
            count(
                &p.store,
                &format!("SELECT count(*) FROM node WHERE kind = 'file'{extra}"),
            )
        };
        p.ingest(&WEB.web);
        assert_eq!(files(" AND key = 'src/cart/total.test.ts'"), 1);
        assert_eq!(p.ingest(&WEB.web2), IngestStatus::Replaced);
        assert_eq!(files(""), 4);
        assert_eq!(files(" AND key = 'src/cart/total.test.ts'"), 0);
        assert_eq!(
            count(
                &p.store,
                "SELECT count(*) FROM node_trigram WHERE node_trigram MATCH '\"total.test\"'"
            ),
            0
        );
        let found = hits(
            &p.store,
            "total.test",
            &SearchOptions {
                project: Some("p"),
                kinds: vec![SearchKind::File],
                ..SearchOptions::default()
            },
        )
        .found()
        .unwrap_or_default();
        assert!(!found
            .iter()
            .any(|h| h.source.file == "src/cart/total.test.ts"));
    }

    #[test]
    fn trigram_query_with_fts_special_characters_does_not_throw() {
        let p = p();
        p.ingest(&WEB.web);
        let r = p.store.read(|c| search(c, "\"a*b:(c", &opts("p"))).unwrap();
        if let Answer::Empty(e) = &r {
            assert!(e.items.is_empty());
        }
    }
}

/// The community and discovery nodes share the node tables with the code index: no query may see them. Two hubs get the same
/// index, one of them with a discovery graph whose nodes carry every kind a payload may name and the paths and words the queries
/// look for; every answer must be the same.
#[test]
fn discovery_nodes_do_not_change_any_code_query() {
    // The kinds a discovery payload may name (validate in ingest_discovery.rs); endpoint and entity are kinds of the code index too.
    let kinds = [
        "code", "document", "section", "endpoint", "entity", "external",
    ];
    let nodes: Vec<serde_json::Value> = kinds
        .iter()
        .map(|k| serde_json::json!({ "id": format!("d-{k}"), "label": format!("PrescriptionDiscovery {k}"), "file": SERVICE, "line": 3, "kind": k, "community": 0, "degree": 1 }))
        .collect();
    let edges: Vec<serde_json::Value> = kinds.windows(2).map(|w| serde_json::json!({ "src": format!("d-{}", w[0]), "dst": format!("d-{}", w[1]), "relation": "calls", "confidence": "EXTRACTED", "weight": 1 })).collect();
    let discovery = serde_json::json!({
        "version": 1, "producer": "ctxhub-louvain", "hub_threshold": 1, "nodes": nodes, "edges": edges,
        "communities": [{ "id": 0, "label": "all", "cohesion": 0.5, "node_count": kinds.len(), "top_nodes": [] }],
    });
    // None: no discovery graph; Some(None): the one the indexer made (INDEXES.v1 carries it); Some(Some(_)): the hand-made one.
    let build = |graph: Option<Option<&serde_json::Value>>| {
        let s = store_with_projects(&[(1, "his")]);
        let dir = tempfile::tempdir().unwrap();
        let dev = new_user(&s, "dev1", Role::Dev);
        let mut v1 = INDEXES.v1.clone();
        v1.discovery_graph = match graph {
            None => None,
            Some(None) => v1.discovery_graph,
            Some(Some(g)) => Some(serde_json::from_value(g.clone()).unwrap()),
        };
        submit(&s, dir.path(), &dev, "his", &v1, "Thêm kê đơn M02F00720").unwrap();
        (s, dir)
    };
    let discovery_nodes = |s: &Store| {
        common::count(
            s,
            "SELECT count(*) FROM node WHERE substr(key, 1, 10) = 'discovery:'",
        )
    };
    let (plain, plain_dir) = build(None);
    let (indexer, indexer_dir) = build(Some(None));
    let (with, with_dir) = build(Some(Some(&discovery)));
    assert_eq!(discovery_nodes(&plain), 0);
    assert!(
        discovery_nodes(&indexer) > 0,
        "the indexer's own discovery graph is stored"
    );
    assert_eq!(discovery_nodes(&with), kinds.len() as i64);

    let snapshot = |s: &Store, dir: &std::path::Path| -> Vec<serde_json::Value> {
        let v = |x: &dyn erased::Ser| x.to_value();
        let mut out: Vec<serde_json::Value> = Vec::new();
        for q in [
            "prescription",
            "PrescriptionDiscovery",
            "CUPrescri",
            "kê đơn",
            "M02F00720",
            "Service.cs",
            "chi dinh",
        ] {
            // The discovery nodes add rows to the node FTS tables, which moves every bm25 score (and with it the order across kinds):
            // the hits are compared as a set, without their scores.
            let hits = s
                .read(|c| {
                    search(
                        c,
                        q,
                        &SearchOptions {
                            project: Some("his"),
                            limit: Some(1000),
                            ..SearchOptions::default()
                        },
                    )
                })
                .unwrap();
            let mut set: Vec<String> = hits
                .found()
                .unwrap_or_default()
                .iter()
                .map(|h| {
                    let mut x = serde_json::to_value(h).unwrap();
                    x.as_object_mut().unwrap().remove("score");
                    x.to_string()
                })
                .collect();
            set.sort();
            out.push(serde_json::json!(set));
        }
        out.push(v(&s
            .read(|c| list_features(c, "his", None, None, None))
            .unwrap()));
        out.push(v(&s
            .read(|c| get_feature(c, "his", "M02F00720", None))
            .unwrap()));
        out.push(v(&s
            .read(|c| feature_summary(c, "his", "M02F00720", None))
            .unwrap()));
        for name in [
            "M02F00720Service.Save",
            "CUPrescription",
            "M02F00720Service",
        ] {
            out.push(v(&s.read(|c| get_symbol(c, "his", name, None)).unwrap()));
            out.push(v(&s.read(|c| impact(c, "his", name, None, 3)).unwrap()));
        }
        for target in [
            "M02F00720Service",
            "M02F00720Service.Save",
            "IM02F00720Service",
        ] {
            let call = Call::new(
                "hub_impact",
                serde_json::json!({ "project": "his", "target": target }),
            );
            out.push(
                s.read(|c| {
                    impact_reply(
                        c,
                        "his",
                        target,
                        ImpactReplyOptions::default(),
                        &call,
                        0,
                        MAX_REPLY_BYTES,
                    )
                })
                .unwrap(),
            );
        }
        out.push(v(&s
            .read(|c| find_flows(c, "his", "prescription", &FlowOptions::default()))
            .unwrap()));
        for q in [SERVICE, "M02F00720Service.Save"] {
            out.push(v(&s
                .read(|c| {
                    symbol_overview(
                        c,
                        "his",
                        q,
                        &OverviewScope {
                            repo: None,
                            branch: None,
                            head: None,
                        },
                    )
                })
                .unwrap()));
        }
        let mut tl = v(&s
            .read(|c| timeline(c, "his", &TimelineFilter::default()))
            .unwrap());
        for sub in tl["submissions"].as_array_mut().unwrap() {
            sub.as_object_mut().unwrap().remove("submitted_at"); // the clock differs between the hubs
        }
        out.push(tl);
        let save = one_symbol(s, "M02F00720Service.Save");
        out.push(v(&s.read(|c| get_source(c, dir, &save.source)).unwrap()));
        out
    };
    let a = snapshot(&plain, plain_dir.path());
    for (name, s, dir) in [
        ("the indexer's", &indexer, &indexer_dir),
        ("the hand-made", &with, &with_dir),
    ] {
        let b = snapshot(s, dir.path());
        assert_eq!(a.len(), b.len());
        for (i, (x, y)) in a.iter().zip(&b).enumerate() {
            assert_eq!(
                x, y,
                "answer {i} changed when {name} discovery graph was ingested"
            );
        }
    }
}

mod erased {
    /// A `&dyn` over anything that serialises.
    pub trait Ser {
        fn to_value(&self) -> serde_json::Value;
    }
    impl<T: serde::Serialize> Ser for T {
        fn to_value(&self) -> serde_json::Value {
            serde_json::to_value(self).unwrap()
        }
    }
}

/// A symbol only the graph lists has no signature and no body: get_source cannot open it, so the search must not offer it.
#[test]
fn a_graph_only_symbol_is_not_returned_by_search() {
    let mut idx = INDEXES.v1.clone();
    let g = idx.graph.as_mut().expect("mini-his has a graph");
    let base = g.symbols[0].clone();
    g.symbols.push(ctxhub_core::format::GSymbol {
        id: "loose-1".into(),
        name: "ZebraLoneHelper".into(),
        qualified: "His.ZebraLoneHelper".into(),
        summary: None,
        module: "x".into(),
        ..base
    });
    let (s, _dir) = syn_hub_for("his", &idx);
    assert_eq!(
        common::count(
            &s,
            "SELECT count(*) FROM node WHERE kind = 'symbol' AND name = 'ZebraLoneHelper'"
        ),
        1,
        "the graph-only symbol is a node"
    );
    for q in ["ZebraLoneHelper", "ZebraLone", "zebra"] {
        let r = hits(
            &s,
            q,
            &SearchOptions {
                project: Some("his"),
                ..SearchOptions::default()
            },
        )
        .found()
        .unwrap_or_default();
        assert!(
            !r.iter().any(|h| h.title.contains("Zebra")),
            "{q}: {:?}",
            r.iter().map(|h| &h.title).collect::<Vec<_>>()
        );
    }
    // every symbol the search does return opens in get_source
    let found = hits(
        &s,
        "CUPrescri",
        &SearchOptions {
            project: Some("his"),
            kinds: vec![SearchKind::Symbol],
            ..SearchOptions::default()
        },
    )
    .found()
    .unwrap();
    assert!(!found.is_empty());
    for h in &found {
        assert!(
            s.read(|c| get_source(c, _dir.path(), &h.source))
                .unwrap()
                .found()
                .is_some(),
            "{}",
            h.title
        );
    }
}

fn syn_hub_for(project: &str, idx: &IndexJson) -> (Store, tempfile::TempDir) {
    let s = store_with_projects(&[(1, project)]);
    let dir = tempfile::tempdir().unwrap();
    let dev = new_user(&s, "dev1", Role::Dev);
    submit(&s, dir.path(), &dev, project, idx, "s").unwrap();
    (s, dir)
}

#[test]
fn parse_date_ms_accepts_what_js_date_parse_accepts_for_iso_forms() {
    use ctxhub_store::queries::history::parse_date_ms;
    let d = 1_767_225_600_000i64; // 2026-01-01T00:00:00Z
    assert_eq!(parse_date_ms("2026-01-01"), Some(d));
    assert_eq!(
        parse_date_ms("2026-01-01T10:00Z"),
        Some(d + 10 * 3_600_000),
        "minutes with Z and no seconds"
    );
    assert_eq!(
        parse_date_ms("2026-01-01T10:00:00+07"),
        Some(d + 3 * 3_600_000),
        "two-digit offset"
    );
    assert_eq!(
        parse_date_ms("2026-01-01T10:00:00.5-0530"),
        Some(d + 15 * 3_600_000 + 30 * 60_000 + 500)
    );
    assert_eq!(
        parse_date_ms("2026-01-01T24:00:00Z"),
        Some(d + 24 * 3_600_000),
        "hour 24"
    );
    assert_eq!(
        parse_date_ms("2026-01-01 10:00:00+07:00"),
        Some(d + 3 * 3_600_000)
    );
    assert_eq!(
        parse_date_ms("2026-01-01T10:00:00"),
        Some(d + 10 * 3_600_000),
        "no zone means UTC"
    );
    for bad in [
        "hôm qua",
        "2026-02-30",
        "2026-01-01T25:00Z",
        "2026-01-01T10:60Z",
        "2026-01-01T10:00:00+7",
        "2026-01-01T10",
    ] {
        assert_eq!(parse_date_ms(bad), None, "{bad}");
    }
}
