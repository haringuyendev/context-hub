//! Port of tests/bench-seed.test.ts, the part that runs on the hub. The rest of that file drives the bench harness itself (bench/run.ts,
//! bench/seed-session.ts, the sample question file), which stays TypeScript; what it needs from the hub is checked here: the route the seed is
//! posted to answers with the counts the harness reads, and the hub's own dedupe makes every seed the latest handoff.
mod common;

use common::Http;
use ctxhub_store::auth::{create_user, user_by_token, Role};
use ctxhub_store::handoff::{latest_handoff, LatestQuery};
use ctxhub_store::queries::history::iso_of;
use ctxhub_store::sessions::{ingest_records, now_ms};
use ctxhub_store::Store;
use serde_json::{json, Value};

fn spec_records() -> Value {
    json!([
        { "seq": 1, "epoch": "e", "kind": "user", "label": "human", "text": "làm cái này", "at": "2026-11-10T09:00:00Z" },
        { "seq": 2, "epoch": "e", "kind": "command", "label": "tool", "text": "bun test", "exit_code": 0, "at": "2026-11-10T09:01:00Z" },
    ])
}

fn seed_body(session: &str, epoch: &str) -> Value {
    let mut records = spec_records();
    for r in records.as_array_mut().unwrap() {
        r["epoch"] = json!(epoch);
    }
    json!({ "agent": "bench", "session": session, "project": "p", "repo": "r", "branch": "main", "head": "h1", "records": records })
}

#[tokio::test]
async fn seeding_posts_the_records_to_the_hub_and_the_reply_counts_what_was_stored() {
    let h = Http::with_projects(&[("p", "P")]);
    let res = h
        .post(
            "/api/session/records",
            Some(&h.dev),
            &seed_body("seed-1", "e1"),
        )
        .await;
    assert_eq!(
        res.pair(),
        (200, json!({ "stored": 2, "duplicates": 0, "rejected": 0 }))
    );
    // the same batch again changes nothing (what the harness relies on when it re-seeds a run)
    let again = h
        .post(
            "/api/session/records",
            Some(&h.dev),
            &seed_body("seed-1", "e1"),
        )
        .await;
    assert_eq!(
        again.pair(),
        (200, json!({ "stored": 0, "duplicates": 2, "rejected": 0 }))
    );
    // the harness fails loudly on a non-2xx reply
    assert_eq!(
        h.post("/api/session/records", None, &seed_body("seed-1", "e1"))
            .await
            .status,
        401
    );
}

#[test]
fn two_consecutive_runs_of_the_seeded_question_each_see_the_seed_as_the_latest_handoff() {
    let store = Store::open_memory().unwrap();
    store
        .write(|c| {
            Ok(c.execute(
                "INSERT INTO projects(slug, name, default_branch) VALUES ('p', 'P', 'main')",
                [],
            )?)
        })
        .unwrap();
    let user = user_by_token(&store, &create_user(&store, "dev", Role::Dev).unwrap())
        .unwrap()
        .unwrap();
    let id_of = |session: &str| -> String {
        store
            .read(|c| {
                Ok(c.query_row(
                    "SELECT id FROM session WHERE agent = 'bench' AND agent_session = ?1",
                    [session],
                    |r| r.get::<_, i64>(0),
                )?)
            })
            .unwrap()
            .to_string()
    };
    let latest = || {
        latest_handoff(
            &store,
            &user,
            &LatestQuery {
                project: "p",
                repo: "r",
                branch: "main",
                head: None,
                exclude_agent_session: None,
                exclude_agent: None,
            },
            now_ms(),
        )
        .unwrap()
        .map(|h| h.session)
    };

    let mut seen: Vec<Option<String>> = Vec::new();
    for run in 1..=2 {
        // the hub's own dedupe (session, epoch, seq) decides: each run posts its seed under a fresh session and epoch
        let seed = format!("seed-{run}");
        let stored = ingest_records(
            &store,
            &user,
            &seed_body(&seed, &format!("e{run}")),
            now_ms(),
        )
        .unwrap();
        assert_eq!(
            (stored.stored, stored.duplicates, stored.rejected),
            (2, 0, 0)
        );
        seen.push(latest());
        // the plugin records the bench run itself: it becomes newer than the seed
        let plugin = json!({
            "agent": "claude-code", "session": format!("run-{run}"), "project": "p", "repo": "r", "branch": "main", "head": "h1",
            "records": [{ "seq": 1, "epoch": "e", "kind": "user", "label": "human", "text": "continue?", "at": iso_of(now_ms()) }],
        });
        ingest_records(&store, &user, &plugin, now_ms()).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(5)); // the next seed is posted strictly later than this recording
    }
    assert_eq!(seen, vec![Some(id_of("seed-1")), Some(id_of("seed-2"))]);
}
