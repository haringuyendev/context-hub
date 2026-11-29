//! Port of tests/server-repos.test.ts. `RepoConfig` is typed in Rust, so the cases that hand `enrollRepo` a value of the wrong type ("unknown conventions is
//! refused", "exclude must be an array of strings", the empty `origin`) go through POST /api/repos, where the route checks them.
mod common;

use common::Http;
use ctxhub_core::config::Conventions;
use ctxhub_store::auth::{create_user, user_by_token, HttpError, Role, User};
use ctxhub_store::repos::{
    enroll_repo, find_repo_by_origin, find_repo_by_path, list_repos, normalize_origin, RepoConfig,
};
use ctxhub_store::Store;
use serde_json::{json, Value};

const A: &str = "/Users/dev/work/billing";
const B: &str = "/Users/dev/other/billing";

struct Hub {
    store: Store,
    admin: User,
    dev: User,
    ba: User,
}

fn hub() -> Hub {
    let store = Store::open_memory().unwrap();
    store
        .write(|c| {
            c.execute("INSERT INTO projects(slug, name, default_branch) VALUES ('medviet', 'MedViet', 'main')", [])?;
            c.execute("INSERT INTO projects(slug, name, default_branch) VALUES ('other', 'Other', 'main')", [])?;
            Ok(())
        })
        .unwrap();
    let user = |name: &str, role| {
        let token = create_user(&store, name, role).unwrap();
        user_by_token(&store, &token).unwrap().unwrap()
    };
    let (admin, dev, ba) = (
        user("admin", Role::Admin),
        user("dev", Role::Dev),
        user("ba", Role::Ba),
    );
    Hub {
        store,
        admin,
        dev,
        ba,
    }
}

fn cfg() -> RepoConfig {
    RepoConfig {
        project: "medviet".into(),
        repo: "his-server".into(),
        origin: "git@gitlab.example.com:medviet/his-server.git".into(),
        local_path: None,
        conventions: Conventions::HisServer,
        default_branch: "develop".into(),
        exclude: vec!["bin".into(), "obj".into()],
        feature_regex: "X(\\d+)".into(),
    }
}

fn with(f: impl FnOnce(&mut RepoConfig)) -> RepoConfig {
    let mut c = cfg();
    f(&mut c);
    c
}

fn path_cfg(f: impl FnOnce(&mut RepoConfig)) -> RepoConfig {
    with(|c| {
        c.repo = "billing".into();
        c.origin = String::new();
        c.local_path = Some(A.into());
        f(c);
    })
}

fn enroll(h: &Hub, user: &User, c: &RepoConfig) -> anyhow::Result<(i64, bool)> {
    enroll_repo(&h.store, user, c, false)
}

fn mv(h: &Hub, user: &User, c: &RepoConfig) -> anyhow::Result<(i64, bool)> {
    enroll_repo(&h.store, user, c, true)
}

fn err<T: std::fmt::Debug>(r: anyhow::Result<T>) -> (u16, String) {
    let e = r.unwrap_err();
    let h = e
        .downcast_ref::<HttpError>()
        .unwrap_or_else(|| panic!("not an HttpError: {e:#}"));
    (h.status, h.message.clone())
}

fn listing(h: &Hub) -> Vec<(String, String, Option<String>)> {
    list_repos(&h.store, None)
        .unwrap()
        .into_iter()
        .map(|r| (r.repo, r.origin, r.local_path))
        .collect()
}

// ---- normalizeOrigin ----

#[test]
fn normalize_origin_ssh_https_and_ssh_forms_agree() {
    for u in [
        "git@gitlab.example.com:medviet/his-server.git",
        "https://user@GitLab.example.com/medviet/his-server.git/",
        "ssh://git@gitlab.example.com/medviet/his-server",
        "http://gitlab.example.com/medviet/his-server/",
    ] {
        assert_eq!(
            normalize_origin(u),
            "gitlab.example.com/medviet/his-server",
            "{u}"
        );
    }
}

#[test]
fn normalize_origin_keeps_port_and_path_case_lower_cases_host_only() {
    assert_eq!(
        normalize_origin("https://Host.Example.com:8443/Group/Repo.git"),
        "host.example.com:8443/Group/Repo"
    );
}

#[test]
fn normalize_origin_credentials_in_the_url_never_reach_the_stored_origin_even_with_an_at_inside_them(
) {
    for u in [
        "https://user:made-up-secret@example.test/group/repo.git",
        "https://oauth2:made-up@secret@example.test/group/repo.git",
        "ssh://user:made-up-secret@example.test/group/repo.git",
    ] {
        assert_eq!(normalize_origin(u), "example.test/group/repo", "{u}");
    }
}

#[test]
fn normalize_origin_non_url_input_is_trimmed_with_lower_cased_host() {
    assert_eq!(normalize_origin("  Local-Dir  "), "local-dir");
    assert_eq!(normalize_origin(" Host/Some/Path "), "host/Some/Path");
}

// ---- enrollRepo ----

#[test]
fn enroll_creates_then_reuses() {
    let h = hub();
    let a = enroll(&h, &h.dev, &cfg()).unwrap();
    let b = enroll(&h, &h.dev, &cfg()).unwrap();
    assert!(a.1);
    assert!(!b.1);
    assert_eq!(b.0, a.0);
}

#[test]
fn re_enrolling_updates_the_stored_config() {
    let h = hub();
    enroll(&h, &h.dev, &cfg()).unwrap();
    let update = with(|c| {
        c.conventions = Conventions::Generic;
        c.default_branch = "main".into();
        c.exclude = vec!["dist".into()];
        c.feature_regex = "Y(\\d+)".into();
    });
    assert!(!enroll(&h, &h.dev, &update).unwrap().1);
    let expected = RepoConfig {
        origin: "gitlab.example.com/medviet/his-server".into(),
        ..update
    };
    assert_eq!(
        find_repo_by_origin(&h.store, "gitlab.example.com/medviet/his-server").unwrap(),
        Some(expected)
    );
}

#[test]
fn same_origin_in_another_project_is_refused() {
    let h = hub();
    enroll(&h, &h.dev, &cfg()).unwrap();
    assert_eq!(
        err(enroll(&h, &h.dev, &with(|c| c.project = "other".into()))),
        (409, "origin_in_other_project".into())
    );
}

#[test]
fn admin_enrolling_into_a_missing_project_creates_it_dev_gets_404() {
    let h = hub();
    assert_eq!(
        err(enroll(&h, &h.dev, &with(|c| c.project = "new".into()))),
        (404, "project_not_found".into())
    );
    enroll(&h, &h.admin, &with(|c| c.project = "new".into())).unwrap();
    let row: (String, String) = h
        .store
        .read(|c| {
            Ok(c.query_row(
                "SELECT name, default_branch FROM projects WHERE slug = 'new'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?)
        })
        .unwrap();
    assert_eq!(row, ("new".to_string(), "develop".to_string()));
}

#[test]
fn ba_may_not_enrol() {
    let h = hub();
    assert_eq!(err(enroll(&h, &h.ba, &cfg())).0, 403);
}

// ---- lookup ----

#[test]
fn find_repo_by_origin_returns_the_stored_config_and_none_for_unknown() {
    let h = hub();
    enroll(&h, &h.dev, &cfg()).unwrap();
    let expected = RepoConfig {
        origin: "gitlab.example.com/medviet/his-server".into(),
        ..cfg()
    };
    assert_eq!(
        find_repo_by_origin(
            &h.store,
            "https://GitLab.example.com/medviet/his-server.git"
        )
        .unwrap(),
        Some(expected)
    );
    assert_eq!(
        find_repo_by_origin(&h.store, "git@gitlab.example.com:nobody/else.git").unwrap(),
        None
    );
}

#[test]
fn list_repos_filters_by_project() {
    let h = hub();
    enroll(&h, &h.dev, &cfg()).unwrap();
    enroll(
        &h,
        &h.dev,
        &with(|c| {
            (c.project, c.repo, c.origin) = ("other".into(), "x".into(), "git@h:o/x.git".into())
        }),
    )
    .unwrap();
    assert_eq!(list_repos(&h.store, None).unwrap().len(), 2);
    let others: Vec<String> = list_repos(&h.store, Some("other"))
        .unwrap()
        .into_iter()
        .map(|r| r.repo)
        .collect();
    assert_eq!(others, ["x"]);
}

// ---- repo name uniqueness ----

#[test]
fn new_origin_with_a_name_already_used_in_the_project_is_refused() {
    let h = hub();
    enroll(&h, &h.dev, &cfg()).unwrap();
    assert_eq!(
        err(enroll(
            &h,
            &h.dev,
            &with(|c| c.origin = "git@gitlab.example.com:medviet/other.git".into())
        )),
        (409, "repo_name_taken".into())
    );
    assert_eq!(list_repos(&h.store, None).unwrap().len(), 1);
}

#[test]
fn same_name_in_a_different_project_is_allowed() {
    let h = hub();
    enroll(&h, &h.dev, &cfg()).unwrap();
    enroll(
        &h,
        &h.dev,
        &with(|c| (c.project, c.origin) = ("other".into(), "git@h:o/x.git".into())),
    )
    .unwrap();
    assert_eq!(list_repos(&h.store, None).unwrap().len(), 2);
}

#[test]
fn re_enrolling_an_origin_under_a_different_name_is_refused_and_changes_nothing() {
    let h = hub();
    enroll(&h, &h.dev, &cfg()).unwrap();
    assert_eq!(
        err(enroll(
            &h,
            &h.dev,
            &with(|c| (c.repo, c.default_branch) = ("renamed".into(), "zzz".into()))
        )),
        (409, "repo_name_mismatch".into())
    );
    let stored = find_repo_by_origin(&h.store, &cfg().origin)
        .unwrap()
        .unwrap();
    assert_eq!(stored.repo, "his-server");
    assert_eq!(stored.default_branch, "develop");
}

fn projects(h: &Hub) -> i64 {
    h.store
        .read(|c| Ok(c.query_row("SELECT COUNT(*) FROM projects", [], |r| r.get(0))?))
        .unwrap()
}

#[test]
fn a_refused_enrolment_by_admin_leaves_no_new_project_behind() {
    let h = hub();
    enroll(&h, &h.dev, &cfg()).unwrap();
    let before = projects(&h);
    assert_eq!(
        err(enroll(
            &h,
            &h.admin,
            &with(|c| c.project = "brand-new".into())
        ))
        .1,
        "origin_in_other_project"
    );
    assert_eq!(projects(&h), before);
}

// ---- enrollRepo input validation (the values RepoConfig cannot hold are checked by the route) ----

async fn enrol_http(h: &Http, over: Value) -> (u16, Value) {
    let mut body = json!({ "project": "medviet", "repo": "his-server", "origin": "git@gitlab.example.com:medviet/his-server.git", "conventions": "his-server", "default_branch": "develop", "exclude": ["bin", "obj"], "feature_regex": "X(\\d+)" });
    for (k, v) in over.as_object().unwrap() {
        body[k] = v.clone();
    }
    h.post("/api/repos", Some(&h.dev), &body).await.pair()
}

fn http_hub() -> Http {
    Http::with_projects(&[("medviet", "MedViet"), ("other", "Other")])
}

#[tokio::test]
async fn unknown_conventions_is_refused_and_nothing_is_written() {
    let h = http_hub();
    assert_eq!(
        enrol_http(&h, json!({ "conventions": "rails" })).await,
        (
            422,
            json!({ "error": 422, "reason": "invalid_field:conventions" })
        )
    );
    assert_eq!(h.count("SELECT COUNT(*) FROM repos"), 0);
}

#[tokio::test]
async fn exclude_must_be_an_array_of_strings() {
    let h = http_hub();
    for exclude in [json!("bin"), json!([1]), json!(["bin", null])] {
        assert_eq!(
            enrol_http(&h, json!({ "exclude": exclude })).await,
            (
                422,
                json!({ "error": 422, "reason": "invalid_field:exclude" })
            )
        );
    }
    assert_eq!(h.count("SELECT COUNT(*) FROM repos"), 0);
}

#[tokio::test]
async fn empty_project_repo_origin_or_default_branch_is_refused() {
    let h = http_hub();
    for name in ["project", "repo", "origin", "default_branch"] {
        assert_eq!(
            enrol_http(&h, json!({ name: "" })).await,
            (
                422,
                json!({ "error": 422, "reason": format!("missing_field:{name}") })
            ),
            "{name}"
        );
    }
    assert_eq!(h.count("SELECT COUNT(*) FROM repos"), 0);
}

#[tokio::test]
async fn conventions_are_judged_after_origin_and_local_path_as_in_bun() {
    let h = http_hub();
    assert_eq!(
        enrol_http(&h, json!({ "conventions": "rails", "origin": "" }))
            .await
            .1["reason"],
        "missing_field:origin"
    );
    assert_eq!(
        enrol_http(&h, json!({ "conventions": "rails", "local_path": A }))
            .await
            .1["reason"],
        "invalid_field:local_path"
    );
    assert_eq!(
        enrol_http(&h, json!({ "conventions": "folder", "exclude": "bin" }))
            .await
            .1["reason"],
        "invalid_field:conventions"
    );
}

#[tokio::test]
async fn a_refused_admin_enrolment_leaves_no_new_project_behind_over_http() {
    let h = http_hub();
    let admin = create_user(&h.store, "root", Role::Admin).unwrap();
    let before = h.count("SELECT COUNT(*) FROM projects");
    let body = json!({ "project": "brand-new", "repo": "r", "origin": "git@h:o/r.git", "conventions": "rails", "default_branch": "main", "exclude": [] });
    assert_eq!(h.post("/api/repos", Some(&admin), &body).await.status, 422);
    assert_eq!(h.count("SELECT COUNT(*) FROM projects"), before);
}

// ---- repos without a remote, identified by path ----

fn q(path: &str) -> String {
    format!("/api/repo?path={}", urlencode(path))
}

fn urlencode(s: &str) -> String {
    s.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

fn path_body(over: Value) -> Value {
    let mut b = json!({ "project": "medviet", "repo": "billing", "origin": "", "local_path": A, "conventions": "generic", "default_branch": "main", "exclude": [], "feature_regex": "" });
    for (k, v) in over.as_object().unwrap() {
        if v.is_null() {
            b.as_object_mut().unwrap().remove(k);
        } else {
            b[k] = v.clone();
        }
    }
    b
}

/// The "doing" lines of the notes in the state of medviet/billing on main.
async fn doings(h: &Http) -> Vec<String> {
    let body = h
        .get(
            "/api/state?project=medviet&repo=billing&branch=main",
            Some(&h.dev),
        )
        .await
        .json();
    body["notes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n["sections"]["doing"].as_str().unwrap().to_string())
        .collect()
}

fn note(session: &str, doing: &str, next: &str) -> Value {
    json!({
        "project": "medviet", "repo": "billing", "branch": "main", "commit": "c1", "session_id": session, "auto": false, "dirty": false,
        "refs": { "files": ["a.cs"], "symbols": [], "features": [], "tickets": [] },
        "sections": { "doing": doing, "done": "", "decisions": "", "abandoned": "", "pointers": "", "next": next },
    })
}

#[test]
fn a_repo_without_an_origin_enrols_by_its_path_and_is_found_by_that_path() {
    let h = hub();
    assert!(enroll(&h, &h.dev, &path_cfg(|_| {})).unwrap().1);
    let generic = path_cfg(|c| c.conventions = Conventions::Generic);
    assert!(!enroll(&h, &h.dev, &generic).unwrap().1);
    assert_eq!(find_repo_by_path(&h.store, A).unwrap(), Some(generic));
    assert!(find_repo_by_path(&h.store, &format!("{A}/"))
        .unwrap()
        .is_some()); // a trailing slash is the same folder
    assert_eq!(find_repo_by_path(&h.store, B).unwrap(), None);
    assert_eq!(find_repo_by_path(&h.store, "relative/path").unwrap(), None);
    assert_eq!(
        listing(&h),
        vec![("billing".to_string(), String::new(), Some(A.to_string()))]
    );
}

#[tokio::test]
async fn a_second_folder_with_a_taken_name_is_refused_move_rebinds_a_path_repo_and_keeps_its_notes()
{
    let h = http_hub();
    let t = Some(h.dev.as_str());
    assert_eq!(
        h.post("/api/repos", t, &path_body(json!({}))).await.status,
        200
    );
    assert_eq!(
        h.post("/api/note", t, &note("s1", "dang lam do", "buoc tiep theo"))
            .await
            .status,
        200
    );

    let taken = h
        .post("/api/repos", t, &path_body(json!({ "local_path": B })))
        .await;
    assert_eq!(
        taken.pair(),
        (409, json!({ "error": 409, "reason": "repo_name_taken" }))
    );

    let moved = h
        .post(
            "/api/repos",
            t,
            &path_body(json!({ "local_path": B, "move": true })),
        )
        .await;
    assert_eq!(
        (moved.status, moved.json()["created"].clone()),
        (200, json!(false))
    );
    assert_eq!(h.get(&q(B), t).await.json()["repo"], "billing");
    assert_eq!(h.get(&q(A), t).await.status, 404);
    let state = h
        .get("/api/state?project=medviet&repo=billing&branch=main", t)
        .await
        .json();
    let doings: Vec<&str> = state["notes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n["sections"]["doing"].as_str().unwrap())
        .collect();
    assert_eq!(doings, ["dang lam do"]);
}

#[test]
fn move_to_a_path_another_repo_already_holds_is_refused() {
    let h = hub();
    enroll(&h, &h.dev, &path_cfg(|_| {})).unwrap();
    enroll(
        &h,
        &h.dev,
        &path_cfg(|c| (c.repo, c.local_path) = ("payroll".into(), Some(B.into()))),
    )
    .unwrap();
    assert_eq!(
        err(mv(&h, &h.dev, &path_cfg(|c| c.local_path = Some(B.into())))),
        (409, "repo_name_mismatch".into())
    );
    assert_eq!(
        find_repo_by_path(&h.store, A).unwrap().unwrap().repo,
        "billing"
    );
}

#[test]
fn move_rebinds_a_repo_that_has_an_origin_to_a_path_a_known_identity_under_the_same_name_is_a_plain_update(
) {
    let h = hub();
    let billing = with(|c| c.repo = "billing".into());
    enroll(&h, &h.dev, &billing).unwrap();
    assert!(!mv(&h, &h.dev, &billing).unwrap().1);
    assert!(!mv(&h, &h.dev, &path_cfg(|_| {})).unwrap().1);
    assert_eq!(
        listing(&h),
        vec![("billing".to_string(), String::new(), Some(A.to_string()))]
    );
}

#[test]
fn move_rebinds_path_to_origin_origin_to_path_and_origin_to_another_origin_one_row_throughout() {
    let h = hub();
    let billing = with(|c| c.repo = "billing".into());
    let first = enroll(&h, &h.dev, &path_cfg(|_| {})).unwrap().0;
    assert_eq!(
        err(enroll(&h, &h.dev, &billing)),
        (409, "repo_name_taken".into())
    ); // without --move nothing changes
    assert_eq!(mv(&h, &h.dev, &billing).unwrap(), (first, false));
    assert_eq!(
        find_repo_by_origin(&h.store, "gitlab.example.com/medviet/his-server")
            .unwrap()
            .unwrap()
            .repo,
        "billing"
    );
    assert_eq!(find_repo_by_path(&h.store, A).unwrap(), None);
    let new_origin = with(|c| {
        (c.repo, c.origin) = (
            "billing".into(),
            "https://git.new.example/team/billing.git".into(),
        )
    });
    assert_eq!(mv(&h, &h.dev, &new_origin).unwrap().0, first);
    assert_eq!(
        find_repo_by_origin(&h.store, "gitlab.example.com/medviet/his-server").unwrap(),
        None
    );
    assert_eq!(
        find_repo_by_origin(&h.store, "git.new.example/team/billing")
            .unwrap()
            .unwrap()
            .repo,
        "billing"
    );
    assert_eq!(
        mv(&h, &h.dev, &path_cfg(|c| c.local_path = Some(B.into())))
            .unwrap()
            .0,
        first
    );
    assert_eq!(
        listing(&h),
        vec![("billing".to_string(), String::new(), Some(B.to_string()))]
    );
}

#[test]
fn move_to_an_identity_another_repo_holds_is_refused_in_this_project_or_another() {
    let h = hub();
    enroll(&h, &h.dev, &path_cfg(|_| {})).unwrap();
    enroll(&h, &h.dev, &cfg()).unwrap();
    enroll(
        &h,
        &h.admin,
        &with(|c| {
            (c.project, c.repo, c.origin) = (
                "other".into(),
                "x".into(),
                "git@gitlab.example.com:other/x.git".into(),
            )
        }),
    )
    .unwrap();
    let billing = with(|c| c.repo = "billing".into());
    assert_eq!(
        err(mv(&h, &h.dev, &billing)),
        (409, "repo_name_mismatch".into())
    );
    let other = with(|c| {
        (c.repo, c.origin) = (
            "billing".into(),
            "git@gitlab.example.com:other/x.git".into(),
        )
    });
    assert_eq!(
        err(mv(&h, &h.dev, &other)),
        (409, "origin_in_other_project".into())
    );
    assert_eq!(
        err(enroll(&h, &h.dev, &billing)),
        (409, "repo_name_mismatch".into())
    );
    assert_eq!(
        find_repo_by_path(&h.store, A).unwrap().unwrap().repo,
        "billing"
    );
}

#[tokio::test]
async fn a_note_submitted_before_a_move_is_in_the_state_after_it_path_to_origin_then_origin_to_path(
) {
    let h = http_hub();
    let t = Some(h.dev.as_str());
    assert_eq!(
        h.post("/api/repos", t, &path_body(json!({}))).await.status,
        200
    );
    assert_eq!(
        h.post("/api/note", t, &note("s1", "truoc khi co remote", ""))
            .await
            .status,
        200
    );

    let to_origin = h.post("/api/repos", t, &path_body(json!({ "origin": "git@gitlab.example.com:medviet/billing.git", "local_path": null, "move": true }))).await;
    assert_eq!(to_origin.status, 200);
    assert_eq!(
        h.get(
            &format!(
                "/api/repo?origin={}",
                urlencode("gitlab.example.com/medviet/billing")
            ),
            t
        )
        .await
        .status,
        200
    );
    assert_eq!(h.get(&q(A), t).await.status, 404);
    assert_eq!(doings(&h).await, ["truoc khi co remote"]);

    assert_eq!(
        h.post("/api/note", t, &note("s2", "sau khi co remote", ""))
            .await
            .status,
        200
    );
    let to_path = h
        .post(
            "/api/repos",
            t,
            &path_body(json!({ "local_path": B, "move": true })),
        )
        .await;
    assert_eq!(to_path.status, 200);
    assert_eq!(h.get(&q(B), t).await.json()["repo"], "billing");
    assert_eq!(
        doings(&h).await,
        ["sau khi co remote", "truoc khi co remote"]
    );
}

#[tokio::test]
async fn local_path_is_required_without_an_origin_refused_with_one_and_must_be_absolute() {
    let h = hub();
    assert_eq!(
        err(enroll(&h, &h.dev, &with(|c| c.origin = String::new()))).1,
        "missing_field:origin"
    );
    assert_eq!(
        err(enroll(&h, &h.dev, &with(|c| c.local_path = Some(A.into())))).1,
        "invalid_field:local_path"
    );
    assert_eq!(
        err(enroll(
            &h,
            &h.dev,
            &path_cfg(|c| c.local_path = Some("rel/dir".into()))
        ))
        .1,
        "invalid_field:local_path"
    );
    assert_eq!(list_repos(&h.store, None).unwrap().len(), 0);
}

#[tokio::test]
async fn an_origin_that_starts_with_local_is_refused_and_never_matches_a_path_repo() {
    let h = http_hub();
    let t = Some(h.dev.as_str());
    assert_eq!(
        h.post("/api/repos", t, &path_body(json!({}))).await.status,
        200
    );
    let dev = h.dev_user();
    for origin in [
        format!("local:{A}"),
        format!(" LOCAL:{A} "),
        "https://local:/Users/dev/work/billing".to_string(),
    ] {
        let c = with(|c| (c.repo, c.origin) = ("x".into(), origin.clone()));
        assert_eq!(
            err(enroll_repo(&h.store, &dev, &c, false)),
            (422, "invalid_field:origin".into()),
            "{origin}"
        );
        let res = h
            .get(&format!("/api/repo?origin={}", urlencode(&origin)), t)
            .await;
        assert_eq!(
            res.pair(),
            (
                422,
                json!({ "error": 422, "reason": "invalid_field:origin" })
            ),
            "{origin}"
        );
    }
    assert_eq!(h.count("SELECT COUNT(*) FROM repos"), 1);
}

#[tokio::test]
async fn get_api_repo_needs_exactly_one_of_origin_and_path() {
    let h = http_hub();
    let t = Some(h.dev.as_str());
    assert_eq!(h.get("/api/repo", t).await.status, 422);
    assert_eq!(
        h.get(&format!("/api/repo?origin=x&path={}", urlencode(A)), t)
            .await
            .status,
        422
    );
    assert_eq!(h.get(&q(A), t).await.status, 404);
}

#[tokio::test]
async fn an_origin_repo_answers_with_no_local_path_and_a_path_repo_with_an_empty_origin() {
    let h = http_hub();
    let t = Some(h.dev.as_str());
    let base = |over: Value| {
        let mut b = json!({ "project": "medviet", "conventions": "generic", "default_branch": "main", "exclude": [], "feature_regex": "" });
        for (k, v) in over.as_object().unwrap() {
            b[k] = v.clone();
        }
        b
    };
    h.post(
        "/api/repos",
        t,
        &base(json!({ "repo": "his", "origin": "https://example.com/org/his.git" })),
    )
    .await;
    h.post(
        "/api/repos",
        t,
        &base(json!({ "repo": "billing", "local_path": A })),
    )
    .await;
    let by_origin = h
        .get(
            &format!(
                "/api/repo?origin={}",
                urlencode("https://example.com/org/his.git")
            ),
            t,
        )
        .await
        .json();
    assert!(by_origin.get("local_path").is_none());
    assert_eq!(by_origin["origin"], "example.com/org/his");
    let by_path = h.get(&q(A), t).await.json();
    assert_eq!(
        (
            by_path["repo"].clone(),
            by_path["origin"].clone(),
            by_path["local_path"].clone()
        ),
        (json!("billing"), json!(""), json!(A))
    );
}
