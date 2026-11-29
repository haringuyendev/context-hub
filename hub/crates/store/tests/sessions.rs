//! Port of tests/server-sessions.test.ts. The HTTP cases (POST /api/session/records, GET /api/session/<id> and their statuses) belong to the
//! server crate (Task 15); the store functions behind them are called with the same bodies. Times are injected as epoch milliseconds.
mod common;

use common::{http_error, new_user};
use ctxhub_store::auth::{Role, User};
use ctxhub_store::handoff::{latest_handoff, own_handoff, LatestQuery, OwnQuery};
use ctxhub_store::queries::history::iso_of;
use ctxhub_store::session_mask::mask_session_text;
use ctxhub_store::sessions::{get_session, ingest_records, now_ms, purge_expired};
use ctxhub_store::Store;
use serde_json::{json, Value};
use std::sync::{RwLock, RwLockReadGuard};
use std::time::Instant;

const DAY: i64 = 86_400_000;

/// Tests that change CTXHUB_SESSION_DAYS hold the write side; every other test holds the read side, so none of them sees the change.
static WINDOW: RwLock<()> = RwLock::new(());

struct Hub {
    store: Store,
    _dir: tempfile::TempDir,
    dev: User,
    ba: User,
    _guard: RwLockReadGuard<'static, ()>,
}

fn hub_at(path: Option<&std::path::Path>) -> Hub {
    let guard = WINDOW.read().unwrap_or_else(|e| e.into_inner());
    let dir = tempfile::tempdir().unwrap();
    let store = match path {
        Some(p) => Store::open(p).unwrap(),
        None => Store::open_memory().unwrap(),
    };
    store.write(|c| Ok(c.execute("INSERT OR IGNORE INTO projects(slug, name, default_branch) VALUES ('medviet', 'M', 'main')", []).map(|_| ())?)).unwrap();
    let dev = new_user(&store, "dev1", Role::Dev);
    let ba = new_user(&store, "ba1", Role::Ba);
    Hub {
        store,
        _dir: dir,
        dev,
        ba,
        _guard: guard,
    }
}

fn hub() -> Hub {
    hub_at(None)
}

/// The TS bound in a release build; an unoptimised build gets room.
fn budget_ms(release: u128) -> u128 {
    if cfg!(debug_assertions) {
        release * 40
    } else {
        release
    }
}

fn rec(seq: i64, over: Value) -> Value {
    common::merge(
        json!({ "seq": seq, "kind": "user", "label": "human", "text": format!("record {seq}"), "at": iso_of(now_ms()) }),
        over,
    )
}

fn batch(records: Vec<Value>, over: Value) -> Value {
    common::merge(
        json!({ "agent": "claude-code", "session": "sess-1", "project": "medviet", "repo": "his", "branch": "main", "head": "abc123", "records": records }),
        over,
    )
}

fn ingest(h: &Hub, body: &Value, now: i64) -> (usize, usize, usize) {
    let r = ingest_records(&h.store, &h.dev, body, now).unwrap();
    (r.stored, r.duplicates, r.rejected)
}

fn dump(s: &Store) -> String {
    let mut parts = ctx_strings(
        s,
        "SELECT coalesce(text, '') || '|' || coalesce(file, '') FROM session_record",
    );
    parts.extend(ctx_strings(
        s,
        "SELECT agent || '|' || repo || '|' || head FROM session",
    ));
    parts.extend(ctx_strings(s, "SELECT text FROM session_record_fts"));
    parts.join("\n")
}

fn ctx_strings(s: &Store, sql: &str) -> Vec<String> {
    common::strings(s, sql)
}

fn texts(s: &Store) -> Vec<String> {
    ctx_strings(s, "SELECT text FROM session_record ORDER BY id")
}

fn count(s: &Store, sql: &str) -> i64 {
    common::count(s, sql)
}

mod session_records_on_the_hub {
    use super::*;

    #[test]
    fn a_batch_is_stored_with_secrets_masked() {
        let h = hub();
        let body = batch(
            vec![
                rec(
                    1,
                    json!({ "text": "dùng cấu hình sau\npassword = hunter2hunter2\nxong" }),
                ),
                rec(
                    2,
                    json!({ "kind": "edit", "label": "tool", "text": null, "file": "src/a.cs", "line": 3, "end_line": 9 }),
                ),
            ],
            json!({}),
        );
        assert_eq!(ingest(&h, &body, now_ms()), (2, 0, 0));
        let view = get_session(&h.store, &h.dev, 1, 0, 500, now_ms())
            .unwrap()
            .unwrap();
        assert_eq!(view.agent, "claude-code");
        assert_eq!(view.records.len(), 2);
        assert_eq!(
            view.records[0]["text"],
            "dùng cấu hình sau\n[ctxhub: redacted password_assign]\nxong"
        );
        let edit = &view.records[1];
        assert_eq!(
            (
                edit["kind"].as_str(),
                edit["file"].as_str(),
                edit["line"].as_i64(),
                edit["end_line"].as_i64()
            ),
            (Some("edit"), Some("src/a.cs"), Some(3), Some(9))
        );
    }

    #[test]
    fn a_password_an_api_key_and_a_connection_string_never_reach_the_database() {
        let h = hub();
        let body = batch(
            vec![
                rec(1, json!({ "text": "password=S3cretPassw0rd!" })),
                rec(
                    2,
                    json!({ "kind": "command", "label": "tool", "text": "curl -H 'x' https://h?api_key=AbCdEf1234567890", "exit_code": 0 }),
                ),
                rec(
                    3,
                    json!({ "text": "Server=db1;Database=his;User Id=sa;Password=Sup3rSecret;" }),
                ),
                rec(
                    4,
                    json!({ "kind": "edit", "label": "tool", "text": null, "file": "config/token=ZZZZZZZZZZZZ.json" }),
                ),
            ],
            json!({}),
        );
        ingest(&h, &body, now_ms());
        let all = dump(&h.store);
        for secret in [
            "S3cretPassw0rd",
            "AbCdEf1234567890",
            "Sup3rSecret",
            "ZZZZZZZZZZZZ",
        ] {
            assert!(!all.contains(secret), "{secret}");
        }
    }

    #[test]
    fn sending_the_same_batch_twice_stores_it_once() {
        let h = hub();
        let body = batch(
            vec![rec(1, json!({})), rec(2, json!({})), rec(3, json!({}))],
            json!({}),
        );
        assert_eq!(ingest(&h, &body, now_ms()), (3, 0, 0));
        assert_eq!(ingest(&h, &body, now_ms()), (0, 3, 0));
        assert_eq!(count(&h.store, "SELECT COUNT(*) FROM session_record"), 3);
        assert_eq!(count(&h.store, "SELECT COUNT(*) FROM session"), 1);
    }

    #[test]
    fn a_ba_user_cannot_post_or_read_session_records() {
        let h = hub();
        ingest(&h, &batch(vec![rec(1, json!({}))], json!({})), now_ms());
        let e = ingest_records(
            &h.store,
            &h.ba,
            &batch(vec![rec(2, json!({}))], json!({})),
            now_ms(),
        )
        .unwrap_err();
        assert_eq!(http_error(&e).0, 403);
        let e = get_session(&h.store, &h.ba, 1, 0, 500, now_ms()).unwrap_err();
        assert_eq!(http_error(&e).0, 403);
        assert!(get_session(&h.store, &h.dev, 1, 0, 500, now_ms())
            .unwrap()
            .is_some());
        assert_eq!(count(&h.store, "SELECT COUNT(*) FROM session_record"), 1);
    }

    #[test]
    fn records_older_than_365_days_are_purged_on_open_and_newer_ones_stay() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("hub.sqlite");
        let h = hub_at(Some(&path));
        let now = now_ms();
        ingest(
            &h,
            &batch(vec![rec(1, json!({ "text": "ancient" }))], json!({})),
            now - 366 * DAY,
        );
        ingest(
            &h,
            &batch(vec![rec(2, json!({ "text": "recent" }))], json!({})),
            now - 364 * DAY,
        );
        drop(h);
        let reopened = Store::open(&path).unwrap();
        assert_eq!(texts(&reopened), ["recent"]);
        assert_eq!(
            count(&reopened, "SELECT COUNT(*) FROM session_record_fts"),
            1
        );
    }

    #[test]
    fn ctxhub_session_days_changes_the_window() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("hub.sqlite");
        let now = now_ms();
        {
            let h = hub_at(Some(&path));
            ingest(
                &h,
                &batch(vec![rec(1, json!({ "text": "ten days" }))], json!({})),
                now - 10 * DAY,
            );
            ingest(
                &h,
                &batch(vec![rec(2, json!({ "text": "two days" }))], json!({})),
                now - 2 * DAY,
            );
        }
        let _w = WINDOW.write().unwrap_or_else(|e| e.into_inner());
        std::env::set_var("CTXHUB_SESSION_DAYS", "5");
        let reopened = Store::open(&path);
        std::env::remove_var("CTXHUB_SESSION_DAYS");
        assert_eq!(texts(&reopened.unwrap()), ["two days"]);
    }

    #[test]
    fn a_long_running_hub_purges_at_most_once_an_hour_from_the_ingest_path() {
        let h = hub();
        let t0 = now_ms();
        ingest(
            &h,
            &batch(vec![rec(1, json!({ "text": "old" }))], json!({})),
            t0 - 400 * DAY,
        ); // received 400 days before t0
        ingest(
            &h,
            &batch(vec![rec(2, json!({ "text": "new" }))], json!({})),
            t0,
        );
        assert_eq!(texts(&h.store), ["new"]);
        // an old row slipped in now stays until the hour is up...
        let old = iso_of(t0 - 400 * DAY);
        h.store
            .write(|c| {
                Ok(c.execute(
                    "INSERT INTO session_record(session_id, seq, epoch, kind, label, text, at, received_at) SELECT id, 99, '', 'user', 'human', 'late old', ?1, ?1 FROM session LIMIT 1",
                    [&old],
                )
                .map(|_| ())?)
            })
            .unwrap();
        ingest(
            &h,
            &batch(vec![rec(3, json!({ "text": "ten min" }))], json!({})),
            t0 + 10 * 60_000,
        );
        assert_eq!(
            count(
                &h.store,
                "SELECT COUNT(*) FROM session_record WHERE text = 'late old'"
            ),
            1
        );
        // ...and goes with the first ingest after it
        ingest(
            &h,
            &batch(vec![rec(4, json!({ "text": "two hours" }))], json!({})),
            t0 + 2 * 3_600_000,
        );
        assert_eq!(
            count(
                &h.store,
                "SELECT COUNT(*) FROM session_record WHERE text = 'late old'"
            ),
            0
        );
    }

    #[test]
    fn a_record_dated_in_the_future_is_still_purged_by_the_time_the_hub_received_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("hub.sqlite");
        let h = hub_at(Some(&path));
        let future = iso_of(now_ms() + 3650 * DAY);
        ingest(
            &h,
            &batch(
                vec![rec(1, json!({ "text": "from the future", "at": future }))],
                json!({}),
            ),
            now_ms() - 400 * DAY,
        );
        drop(h);
        assert_eq!(
            count(
                &Store::open(&path).unwrap(),
                "SELECT COUNT(*) FROM session_record"
            ),
            0
        );
    }

    #[test]
    fn a_batch_with_bad_records_stores_the_good_ones_and_counts_the_rest() {
        let h = hub();
        let body = batch(
            vec![
                rec(1, json!({})),
                rec(2, json!({ "kind": "nonsense" })),
                rec(3, json!({ "at": "not a date" })),
                rec(4, json!({ "seq": -1 })),
                rec(5, json!({ "label": 7 })),
                rec(6, json!({})),
            ],
            json!({}),
        );
        assert_eq!(ingest(&h, &body, now_ms()), (2, 0, 4));
        assert_eq!(
            ctx_strings(
                &h.store,
                "SELECT CAST(seq AS TEXT) FROM session_record ORDER BY seq"
            ),
            ["1", "6"]
        );
    }

    #[test]
    fn the_same_seq_under_a_new_journal_epoch_is_a_new_record() {
        let h = hub();
        ingest(
            &h,
            &batch(
                vec![rec(1, json!({ "epoch": "aaa", "text": "first life" }))],
                json!({}),
            ),
            now_ms(),
        );
        let r = ingest(
            &h,
            &batch(
                vec![
                    rec(1, json!({ "epoch": "bbb", "text": "second life" })),
                    rec(1, json!({ "epoch": "aaa", "text": "first life" })),
                ],
                json!({}),
            ),
            now_ms(),
        );
        assert_eq!(r, (1, 1, 0));
        assert_eq!(texts(&h.store), ["first life", "second life"]);
    }

    #[test]
    fn a_git_sha_a_uuid_a_normal_url_a_plain_flag_and_ordinary_words_stay_unmasked_and_markers_are_whole(
    ) {
        for text in [
            "commit 9fceb02d0ae598e95dc970b74767f19372d61af8 fixed it",
            "id 3f2b8c1e-7a4d-4e9b-9c1a-0b6d5e8f7a21",
            "see https://github.com/org/repo/pull/42?tab=files",
            "the token count is 300",
            "mkdir -p /tmp/out && mysql -u root his",
            "password rotation is due",
        ] {
            assert_eq!(mask_session_text(text), text);
        }
        let out = mask_session_text("for example password=Hunter2Secret! and postgres://a:Pw12345678@h/db, sk-abcdefghijklmnop1234 Bearer abcdefghijklmnopqrstuvwx");
        let stripped = regex::Regex::new(r"\[ctxhub: redacted [a-z_]+\]")
            .unwrap()
            .replace_all(&out, "")
            .to_string();
        assert!(!stripped.contains("redacted"));
        assert!(!stripped.contains('[') && !stripped.contains(']'));
        assert!(out.contains("for example [ctxhub: redacted password_assign] and postgres://a:[ctxhub: redacted url_credentials]@h/db"), "{out}");
    }

    #[test]
    fn a_160k_character_adversarial_text_is_masked_in_well_under_a_second() {
        let h = hub();
        let started = Instant::now();
        let body = batch(
            vec![
                rec(1, json!({ "text": "-p".repeat(80_000) })),
                rec(2, json!({ "text": "Server=".repeat(23_000) })),
                rec(3, json!({ "text": "a://".repeat(40_000) })),
            ],
            json!({}),
        );
        let r = ingest(&h, &body, now_ms());
        assert!(
            started.elapsed().as_millis() < budget_ms(500),
            "{:?}",
            started.elapsed()
        );
        assert_eq!((r.0, r.2), (3, 0));
    }

    #[test]
    fn every_adversarial_family_masks_a_16384_character_window_in_under_100_ms() {
        let fill = |s: &str| {
            s.repeat(16_384 / s.len() + 1)
                .chars()
                .take(16_384)
                .collect::<String>()
        };
        let inputs: Vec<String> = vec![
            fill("Server=a;"),
            fill("Server=;"),
            format!("{}{}", "Host=".repeat(3000), ";".repeat(1000))
                .chars()
                .take(16_384)
                .collect(),
            fill("Server="),
            format!("mysql {}", fill("-p")),
            fill("a://"),
            fill("password="),
            fill("eyJ"),
            fill("eyJa."),
            fill("QUJD+/"),
            fill("-----BEGIN RSA PRIVATE KEY-----"),
            fill("Data Source=x;Pwd"),
            fill("password is "),
            fill("Bearer "),
        ];
        for input in &inputs {
            let started = Instant::now();
            mask_session_text(input);
            assert!(
                started.elapsed().as_millis() < budget_ms(100),
                "{:?} on {}",
                started.elapsed(),
                &input[..20]
            );
        }
        let h = hub();
        let started = Instant::now();
        let body = batch(
            inputs
                .iter()
                .take(10)
                .enumerate()
                .map(|(i, t)| rec(i as i64 + 1, json!({ "text": t })))
                .collect(),
            json!({}),
        );
        let r = ingest(&h, &body, now_ms());
        assert!(
            started.elapsed().as_millis() < budget_ms(500),
            "{:?}",
            started.elapsed()
        );
        assert_eq!((r.0, r.2), (10, 0));
    }

    #[test]
    fn a_secret_cut_at_the_16384_mask_window_edge_leaves_no_fragment() {
        let h = hub();
        let secret = "wJalrXUtnFEMI/K7MDENG/bPxRfiCYzEXAMPLEKY";
        let head = format!("sk-{} ", "A".repeat(8997));
        let text = format!(
            "{head}{}{secret}{}",
            "b".repeat(16_345 - head.len()),
            " tail".repeat(100)
        );
        assert_eq!(text.find(secret), Some(16_345));
        ingest(
            &h,
            &batch(vec![rec(1, json!({ "text": text }))], json!({})),
            now_ms(),
        );
        let stored = &texts(&h.store)[0];
        for i in 0..=(secret.len() - 8) {
            assert!(!stored.contains(&secret[i..i + 8]), "{}", &secret[i..i + 8]);
        }
        let stripped = regex::Regex::new(r"\[ctxhub: redacted [a-z_]+\]")
            .unwrap()
            .replace_all(stored, "")
            .to_string();
        assert!(!stripped.contains("[ctxhub"));
    }

    #[test]
    fn the_bounded_connection_string_rule_still_masks_sql_server_strings() {
        let out = mask_session_text("conn Data Source=db;Initial Catalog=his;Pwd=Zq81secret; and Host=h;Port=5432;Password=Ab12cd");
        assert!(!out.contains("Zq81"));
        assert!(!out.contains("Ab12"));
    }

    #[test]
    fn a_cut_that_lands_inside_a_marker_leaves_no_partial_marker() {
        let h = hub();
        let marker = "[ctxhub: redacted password_assign]";
        for offset in [1usize, 10, 20, 33] {
            // the 8000 cut falls 1, 10, 20, 33 characters into the marker
            let text = format!(
                "{} password=Zq81LmN4pQ7rT0vXy tail",
                "a".repeat(8000 - offset)
            );
            ingest(
                &h,
                &batch(
                    vec![rec(offset as i64, json!({ "text": text }))],
                    json!({ "session": format!("cut-{offset}") }),
                ),
                now_ms(),
            );
        }
        let rows = texts(&h.store);
        assert_eq!(rows.len(), 4);
        for text in rows {
            assert!(text.chars().count() <= 8000);
            assert!(
                !text.replacen(marker, "", 1).contains("[ctxhub"),
                "{}",
                &text[text.len() - 40..]
            );
            assert!(!text.contains("Zq81"));
        }
    }

    #[test]
    fn a_secret_across_the_8000_character_cut_is_masked_before_the_cut() {
        let h = hub();
        let text = format!("{} password=Zq81LmN4pQ7rT0vXy tail", "a".repeat(7990));
        ingest(
            &h,
            &batch(vec![rec(1, json!({ "text": text }))], json!({})),
            now_ms(),
        );
        let stored = &texts(&h.store)[0];
        assert!(!stored.contains("Zq81"));
        assert!(!stored.contains("password=Zq"));
    }

    #[test]
    fn free_text_secrets_never_reach_the_database_file_its_log_or_the_search_index() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("hub.sqlite");
        let h = hub_at(Some(&path));
        let secrets = [
            "sk-proj-Zq81LmN4pQ7rT0vXyAbCdEf",
            "ghp_Zq81LmN4pQ7rT0vXyAbCdEfGh1",
            "xoxb-1234567890-Zq81LmN4pQ7rT0v",
            "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiJxbHp4In0.Zq81LmN4pQ7rT0vXyAb",
            "S3cretPwUrl77",
            "Hunter2Secret",
            "Hunter3Prose",
            "MIIEvQIBADANBgkqhkiG9w0BAQEFAASC",
            "BodyLineTwoOfTheKey",
            "Bearer-Value-Zq81LmN4pQ7rT0vXy",
            "MatKhauVN12345",
            "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEYzz",
            "Zq81LmN4pQ7rT0vXyAbCdEfGh1Ij2Kl3Mn4Op5Qr",
            "dGhpcyBpcyBhbiBhenVyZSBrZXkgZm9yIHRlc3Rz+Zq81==",
            "T0123ABCD/B0456EFGH/Zq81LmN4pQ7rT0vXyAb",
            "S3cretMysql",
            "S3 cret quoted",
        ];
        let lines = [
            format!("export KEY={}", secrets[0]), format!("git push https://{}@github.com/x/y", secrets[1]), format!("slack {}", secrets[2]), format!("jwt {}", secrets[3]),
            format!("postgres://admin:{}@db.local:5432/his", secrets[4]), format!("for example password={}!", secrets[5]), format!("set the DB password to {}", secrets[6]),
            format!("-----BEGIN RSA PRIVATE KEY-----\n{}\n{}\n-----END RSA PRIVATE KEY-----\nafter the key", secrets[7], secrets[8]),
            format!("curl -H \"Authorization: Bearer {}\" https://api.example.com/v1", secrets[9]), format!("mật khẩu là {}", secrets[10]),
            format!("aws_secret_access_key = {}", secrets[11]), format!("cfg {} end", secrets[12]),
            format!("DefaultEndpointsProtocol=https;AccountName=his;AccountKey={};EndpointSuffix=core", secrets[13]),
            format!("curl -X POST https://hooks.slack.com/services/{} -d hi", secrets[14]), format!("mysql -uroot -p{} his", secrets[15]),
            format!("mysqldump -u root -p'{}' his", secrets[16]),
        ];
        let mut records: Vec<Value> = lines
            .iter()
            .enumerate()
            .map(|(i, t)| rec(i as i64 + 1, json!({ "text": t })))
            .collect();
        records.push(rec(50, json!({ "kind": "edit", "label": "tool", "text": null, "file": format!("dumps/password={}/a.cs", secrets[5]) })));
        assert_eq!(
            ingest(&h, &batch(records, json!({})), now_ms()),
            (lines.len() + 1, 0, 0)
        );
        let stored = ctx_strings(
            &h.store,
            "SELECT text FROM session_record WHERE kind = 'user' ORDER BY seq",
        )
        .join("\n");
        assert!(stored.contains("after the key")); // the rest of the text stays readable
        assert!(stored.contains("postgres://admin:"));
        let fts = ctx_strings(&h.store, "SELECT text FROM session_record_fts").join("\n");
        h.store
            .write(|c| Ok(c.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?))
            .unwrap();
        let mut files: Vec<u8> = std::fs::read(&path).unwrap();
        let wal = dir.path().join("hub.sqlite-wal");
        if wal.exists() {
            files.extend(std::fs::read(wal).unwrap());
        }
        for secret in secrets {
            assert!(!stored.contains(secret), "stored: {secret}");
            assert!(!fts.contains(secret), "fts: {secret}");
            assert!(
                !files.windows(secret.len()).any(|w| w == secret.as_bytes()),
                "file: {secret}"
            );
        }
    }

    #[test]
    fn the_server_log_has_counts_and_sizes_no_record_text() {
        let h = hub();
        ingest(
            &h,
            &batch(
                vec![
                    rec(1, json!({ "text": "the quick brown fox" })),
                    rec(2, json!({ "text": "jumps over" })),
                ],
                json!({}),
            ),
            now_ms(),
        );
        let rows: Vec<(String, i64)> = h
            .store
            .read(|c| {
                let mut q = c.prepare(
                    "SELECT args_json, result_count FROM tool_log WHERE tool = 'session_records'",
                )?;
                let v = q
                    .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                Ok(v)
            })
            .unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].1, 2);
        let args: Value = serde_json::from_str(&rows[0].0).unwrap();
        assert_eq!(args["records"], 2);
        assert!(args["bytes"].as_i64().unwrap() > 0);
        assert!(!rows[0].0.contains("quick brown fox") && !rows[0].0.contains("jumps over"));
    }
}

mod retention_on_reads_and_for_candidates {
    use super::*;

    #[test]
    fn an_idle_hub_forgets_a_read_after_365_days_finds_nothing_with_no_ingest_and_no_reopen() {
        let h = hub();
        let t0 = now_ms();
        ingest(
            &h,
            &batch(vec![rec(1, json!({ "text": "old words" }))], json!({})),
            t0,
        );
        let id: i64 = count(&h.store, "SELECT id FROM session");
        assert_eq!(
            get_session(&h.store, &h.dev, id, 0, 500, t0 + 10 * 60_000)
                .unwrap()
                .unwrap()
                .records
                .len(),
            1
        );
        let later = t0 + 366 * DAY;
        assert!(get_session(&h.store, &h.dev, id, 0, 500, later)
            .unwrap()
            .is_none());
        assert_eq!(count(&h.store, "SELECT COUNT(*) FROM session_record"), 0);

        ingest(
            &h,
            &batch(
                vec![rec(1, json!({ "text": "again" }))],
                json!({ "session": "sess-2" }),
            ),
            t0 + 400 * DAY,
        );
        let q = |extra: &'static str| LatestQuery {
            project: "medviet",
            repo: "his",
            branch: "main",
            exclude_agent_session: Some(extra),
            ..LatestQuery::default()
        };
        let much = t0 + 400 * DAY + 366 * DAY;
        assert!(latest_handoff(&h.store, &h.dev, &q("other"), much)
            .unwrap()
            .is_none());
        ingest(
            &h,
            &batch(
                vec![rec(1, json!({ "text": "third" }))],
                json!({ "session": "sess-3" }),
            ),
            t0 + 800 * DAY,
        );
        let own = OwnQuery {
            project: "medviet",
            repo: "his",
            branch: "main",
            agent_session: "sess-3",
            ..OwnQuery::default()
        };
        assert!(
            own_handoff(&h.store, &h.dev, &own, t0 + 800 * DAY + 366 * DAY)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn pending_and_rejected_candidates_older_than_the_window_go_accepted_ones_stay() {
        let h = hub();
        let now = now_ms();
        let old = iso_of(now - 400 * DAY);
        let fresh = iso_of(now);
        h.store
            .write(|c| {
                let ins = |rid: i64, state: &str, at: &str| {
                    c.execute(
                        "INSERT INTO candidate(project_id, repo, session_id, record_id, text, evidence_json, state, created_at) VALUES (1, 'his', 1, ?1, 't', '{}', ?2, ?3)",
                        rusqlite::params![rid, state, at],
                    )
                    .map(|_| ())
                };
                ins(1, "pending", &old)?;
                ins(2, "rejected", &old)?;
                ins(3, "accepted", &old)?;
                ins(4, "pending", &fresh)?;
                purge_expired(c, now, 365.0)?;
                Ok(())
            })
            .unwrap();
        assert_eq!(
            ctx_strings(
                &h.store,
                "SELECT CAST(record_id AS TEXT) FROM candidate ORDER BY record_id"
            ),
            ["3", "4"]
        );
    }
}
