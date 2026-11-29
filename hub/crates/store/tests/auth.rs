//! Port of tests/server-auth.test.ts (the hub-admin CLI cases belong to the CLI task).
use ctxhub_store::auth::{
    create_user, hash_token, require_role, revoke_user, rotate_token, user_by_token, HttpError,
    Role, User,
};
use ctxhub_store::Store;

#[test]
fn create_user_issues_ch_token_of_length_35_and_authenticate_resolves_role() {
    let s = Store::open_memory().unwrap();
    let token = create_user(&s, "linh", Role::Ba).unwrap();
    assert!(token.starts_with("ch_"));
    assert_eq!(token.len(), 35);
    assert!(token[3..].chars().all(|c| c.is_ascii_alphanumeric()));
    let u = user_by_token(&s, &token).unwrap().unwrap();
    assert_eq!(u.name, "linh");
    assert_eq!(u.role, Role::Ba);
    assert!(u.id > 0);
}

#[test]
fn accepts_a_bearer_header_value() {
    let s = Store::open_memory().unwrap();
    let token = create_user(&s, "linh", Role::Ba).unwrap();
    assert_eq!(
        user_by_token(&s, &format!("Bearer {token}"))
            .unwrap()
            .unwrap()
            .name,
        "linh"
    );
}

#[test]
fn unknown_empty_malformed_tokens_give_none() {
    let s = Store::open_memory().unwrap();
    create_user(&s, "linh", Role::Ba).unwrap();
    assert!(user_by_token(&s, &format!("ch_{}", "a".repeat(32)))
        .unwrap()
        .is_none());
    assert!(user_by_token(&s, "").unwrap().is_none());
    assert!(user_by_token(&s, "Bearer ").unwrap().is_none());
    assert!(user_by_token(&s, "Basic abc").unwrap().is_none());
}

#[test]
fn token_is_stored_only_as_sha256_hex_hash() {
    let s = Store::open_memory().unwrap();
    let token = create_user(&s, "linh", Role::Ba).unwrap();
    let h: String = s
        .write(|c| {
            Ok(
                c.query_row("SELECT token_hash FROM users WHERE name='linh'", [], |r| {
                    r.get(0)
                })?,
            )
        })
        .unwrap();
    assert_eq!(h.len(), 64);
    assert!(h
        .chars()
        .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
    assert!(!h.contains(&token));
    assert_eq!(h, hash_token(&token));
    assert_eq!(
        hash_token("abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
}

#[test]
fn revoked_user_cannot_authenticate() {
    let s = Store::open_memory().unwrap();
    let token = create_user(&s, "linh", Role::Ba).unwrap();
    assert!(revoke_user(&s, "linh").unwrap());
    assert!(user_by_token(&s, &token).unwrap().is_none());
}

#[test]
fn duplicate_user_and_bad_role_fail_revoke_unknown_is_false() {
    let s = Store::open_memory().unwrap();
    create_user(&s, "linh", Role::Ba).unwrap();
    let e = create_user(&s, "linh", Role::Dev).unwrap_err();
    assert!(e.to_string().contains("linh"));
    assert!("boss".parse::<Role>().is_err());
    assert_eq!("admin".parse::<Role>().unwrap(), Role::Admin);
    assert!(!revoke_user(&s, "nobody").unwrap());
}

#[test]
fn two_users_get_different_tokens() {
    let s = Store::open_memory().unwrap();
    assert_ne!(
        create_user(&s, "a", Role::Dev).unwrap(),
        create_user(&s, "b", Role::Dev).unwrap()
    );
}

#[test]
fn require_role_gives_403_with_exact_message() {
    let user = User {
        id: 1,
        name: "linh".into(),
        role: Role::Ba,
    };
    let err = require_role(&user, &[Role::Dev]).unwrap_err();
    let http = err.downcast_ref::<HttpError>().unwrap();
    assert_eq!(http.status, 403);
    assert_eq!(http.message, "role ba không được phép");
    assert!(require_role(&user, &[Role::Dev, Role::Ba]).is_ok());
}

#[test]
fn rotate_token_replaces_the_old_one() {
    let s = Store::open_memory().unwrap();
    let old = create_user(&s, "linh", Role::Dev).unwrap();
    let new = rotate_token(&s, "linh").unwrap();
    assert!(user_by_token(&s, &old).unwrap().is_none());
    assert_eq!(user_by_token(&s, &new).unwrap().unwrap().name, "linh");
    assert!(rotate_token(&s, "ghost").is_err());
}

/// A token of the shape src/auth.ts generates: "ch_" + 32 alphanumerics.
const BUN_TOKEN: &str = "ch_Zk3Qp9aVx2Lm7RtYb4NcHd8WsEf6UgJ1";

#[test]
fn bun_token_still_authenticates() {
    assert_eq!(BUN_TOKEN.len(), 35);
    let s = Store::open_memory().unwrap();
    s.write(|c| {
        c.execute(
            "INSERT INTO users(name, role, token_hash) VALUES ('old', 'dev', ?1)",
            [hash_token(BUN_TOKEN)],
        )?;
        Ok(())
    })
    .unwrap();
    let u = user_by_token(&s, BUN_TOKEN).unwrap().unwrap();
    assert_eq!((u.name.as_str(), u.role), ("old", Role::Dev));
}

#[test]
fn revoked_or_wrong_token_is_none() {
    let s = Store::open_memory().unwrap();
    let t = create_user(&s, "linh", Role::Dev).unwrap();
    assert!(user_by_token(&s, "tok-wrong").unwrap().is_none());
    revoke_user(&s, "linh").unwrap();
    assert!(user_by_token(&s, &t).unwrap().is_none());
}
