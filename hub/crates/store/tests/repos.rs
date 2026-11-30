//! Cases of tests/server-repos.test.ts that cover `repos.rs` (normalisation, enrolment rules, lookup by origin and path).
use ctxhub_core::config::Conventions;
use ctxhub_store::auth::{create_user, user_by_token, HttpError, Role, User};
use ctxhub_store::repos::{
    enroll_repo, enroll_repo_declared, find_repo_by_origin, find_repo_by_path, list_repos,
    normalize_origin, RepoConfig,
};
use ctxhub_store::Store;

fn user(s: &Store, name: &str, role: Role) -> User {
    let t = create_user(s, name, role).unwrap();
    user_by_token(s, &t).unwrap().unwrap()
}

fn cfg(project: &str, repo: &str, origin: &str) -> RepoConfig {
    RepoConfig {
        project: project.into(),
        repo: repo.into(),
        origin: origin.into(),
        local_path: None,
        conventions: Conventions::HisServer,
        default_branch: "main".into(),
        exclude: vec![],
        feature_regex: String::new(),
    }
}

fn status(e: anyhow::Error) -> (u16, String) {
    let h = e.downcast_ref::<HttpError>().unwrap();
    (h.status, h.message.clone())
}

#[test]
fn normalize_origin_handles_common_remote_forms() {
    for (input, want) in [
        (
            "https://GitLab.Example.com/Group/Repo.git",
            "gitlab.example.com/Group/Repo",
        ),
        ("https://user:tok@host.io:8443/a/b/", "host.io:8443/a/b"),
        ("git@github.com:Org/Repo.git", "github.com/Org/Repo"),
        ("ssh://git@host/a/b.git", "host/a/b"),
        ("host.io/a/b", "host.io/a/b"),
    ] {
        assert_eq!(normalize_origin(input), want, "{input}");
    }
}

#[test]
fn admin_enrols_a_repo_and_re_enrolling_updates_it() {
    let s = Store::open_memory().unwrap();
    let admin = user(&s, "root", Role::Admin);
    let (id, created) = enroll_repo(
        &s,
        &admin,
        &cfg("his", "his-server", "git@h.io:g/his-server.git"),
        false,
    )
    .unwrap();
    assert!(created);
    let mut again = cfg("his", "his-server", "https://h.io/g/his-server");
    again.default_branch = "develop".into();
    assert_eq!(enroll_repo(&s, &admin, &again, false).unwrap(), (id, false));
    let found = find_repo_by_origin(&s, "git@h.io:g/his-server.git")
        .unwrap()
        .unwrap();
    assert_eq!(
        (found.default_branch.as_str(), found.origin.as_str()),
        ("develop", "h.io/g/his-server")
    );
    assert!(!found.feature_regex.is_empty());
    assert_eq!(list_repos(&s, Some("his")).unwrap().len(), 1);
    assert!(list_repos(&s, Some("other")).unwrap().is_empty());
}

#[test]
fn role_and_project_rules() {
    let s = Store::open_memory().unwrap();
    let admin = user(&s, "root", Role::Admin);
    let dev = user(&s, "d", Role::Dev);
    let ba = user(&s, "b", Role::Ba);
    assert_eq!(
        status(enroll_repo(&s, &ba, &cfg("his", "r", "h.io/r"), false).unwrap_err()).0,
        403
    );
    assert_eq!(
        status(enroll_repo(&s, &dev, &cfg("his", "r", "h.io/r"), false).unwrap_err()),
        (404, "project_not_found".into())
    );
    assert!(list_repos(&s, None).unwrap().is_empty());
    enroll_repo(&s, &admin, &cfg("his", "r", "h.io/r"), false).unwrap();
    enroll_repo(&s, &dev, &cfg("his", "r2", "h.io/r2"), false).unwrap();
    assert_eq!(
        status(enroll_repo(&s, &admin, &cfg("other", "r", "h.io/r"), false).unwrap_err()),
        (409, "origin_in_other_project".into())
    );
    assert_eq!(
        status(enroll_repo(&s, &admin, &cfg("his", "x", "h.io/r"), false).unwrap_err()),
        (409, "repo_name_mismatch".into())
    );
    assert_eq!(
        status(enroll_repo(&s, &admin, &cfg("his", "r", "h.io/new"), false).unwrap_err()),
        (409, "repo_name_taken".into())
    );
    let (_, created) = enroll_repo(&s, &admin, &cfg("his", "r", "h.io/new"), true).unwrap();
    assert!(!created);
    assert!(find_repo_by_origin(&s, "h.io/r").unwrap().is_none());
    assert!(find_repo_by_origin(&s, "h.io/new").unwrap().is_some());
}

#[test]
fn a_repo_without_remote_is_found_by_path_and_the_path_key_cannot_be_claimed() {
    let s = Store::open_memory().unwrap();
    let admin = user(&s, "root", Role::Admin);
    let mut c = cfg("his", "folder", "");
    c.conventions = Conventions::Folder;
    c.local_path = Some("/work/a/../folder".into());
    enroll_repo(&s, &admin, &c, false).unwrap();
    let found = find_repo_by_path(&s, "/work/folder/").unwrap().unwrap();
    assert_eq!(
        (found.origin.as_str(), found.local_path.as_deref()),
        ("", Some("/work/folder"))
    );
    assert!(find_repo_by_path(&s, "relative/folder").unwrap().is_none());
    assert_eq!(
        status(find_repo_by_origin(&s, "local:/work/folder").unwrap_err()),
        (422, "invalid_field:origin".into())
    );
    let mut bad = cfg("his", "x", "h.io/x");
    bad.conventions = Conventions::Folder;
    assert_eq!(
        status(enroll_repo(&s, &admin, &bad, false).unwrap_err()).1,
        "invalid_field:conventions"
    );
    assert_eq!(
        status(enroll_repo(&s, &admin, &cfg("his", "x", ""), false).unwrap_err()).1,
        "missing_field:origin"
    );
}

#[test]
fn enrolling_a_generic_repo_with_empty_regex_stores_empty() {
    let s = Store::open_memory().unwrap();
    let admin = user(&s, "root", Role::Admin);
    let mut c = cfg("shop", "shop-api", "git@h.io:g/shop-api.git");
    c.conventions = Conventions::Generic;
    enroll_repo(&s, &admin, &c, false).unwrap();
    let found = find_repo_by_origin(&s, "git@h.io:g/shop-api.git")
        .unwrap()
        .unwrap();
    assert_eq!(found.feature_regex, "");
}

#[test]
fn enrolling_his_server_without_a_declared_regex_stores_the_his_server_regex() {
    let s = Store::open_memory().unwrap();
    let admin = user(&s, "root", Role::Admin);
    let c = cfg("his", "his-server", "git@h.io:g/his-server.git");
    enroll_repo_declared(&s, &admin, &c, None, false).unwrap();
    let found = find_repo_by_origin(&s, "git@h.io:g/his-server.git")
        .unwrap()
        .unwrap();
    assert_eq!(
        found.feature_regex,
        ctxhub_core::config::HIS_SERVER_FEATURE_REGEX
    );
}

#[test]
fn enrolling_his_server_with_an_explicit_empty_regex_stores_empty() {
    let s = Store::open_memory().unwrap();
    let admin = user(&s, "root", Role::Admin);
    let c = cfg("his", "his-server", "git@h.io:g/his-server.git");
    enroll_repo_declared(&s, &admin, &c, Some(""), false).unwrap();
    let found = find_repo_by_origin(&s, "git@h.io:g/his-server.git")
        .unwrap()
        .unwrap();
    assert_eq!(found.feature_regex, "");
}

#[test]
fn re_enrolling_without_a_declared_regex_keeps_the_stored_one() {
    use ctxhub_core::config::HIS_SERVER_FEATURE_REGEX;
    let s = Store::open_memory().unwrap();
    let admin = user(&s, "root", Role::Admin);
    let mut c = cfg("web", "turbo-web", "git@h.io:g/turbo-web.git");
    c.conventions = Conventions::Generic;
    enroll_repo_declared(&s, &admin, &c, Some(HIS_SERVER_FEATURE_REGEX), false).unwrap();
    assert!(!enroll_repo_declared(&s, &admin, &c, None, false).unwrap().1);
    let found = find_repo_by_origin(&s, "git@h.io:g/turbo-web.git")
        .unwrap()
        .unwrap();
    assert_eq!(found.feature_regex, HIS_SERVER_FEATURE_REGEX);
}

#[test]
fn re_enrolling_with_an_explicit_empty_regex_turns_it_off() {
    use ctxhub_core::config::HIS_SERVER_FEATURE_REGEX;
    let s = Store::open_memory().unwrap();
    let admin = user(&s, "root", Role::Admin);
    let mut c = cfg("web", "turbo-web", "git@h.io:g/turbo-web.git");
    c.conventions = Conventions::Generic;
    enroll_repo_declared(&s, &admin, &c, Some(HIS_SERVER_FEATURE_REGEX), false).unwrap();
    enroll_repo_declared(&s, &admin, &c, Some(""), false).unwrap();
    let found = find_repo_by_origin(&s, "git@h.io:g/turbo-web.git")
        .unwrap()
        .unwrap();
    assert_eq!(found.feature_regex, "");
}
