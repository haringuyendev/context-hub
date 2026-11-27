//! Usage measures: one row per read-tool reply, sizes only. Never a query, an argument or any answer text, so the
//! table can be read by an admin without exposing what anybody asked.
use crate::Store;
use anyhow::Result;
use serde::Serialize;
use serde_json::{Map, Value};

pub struct UsageRecord<'a> {
    pub user: i64,
    pub session: Option<&'a str>,
    pub tool: &'a str,
    pub mode: Option<&'a str>,
    pub served: i64,
    pub source: i64,
}

/// Records one call. Never fails the caller: a failed write is dropped (measuring is best effort).
pub fn record_usage(store: &Store, u: &UsageRecord) {
    let _ = store.write(|c| {
        c.execute(
            "INSERT INTO usage(user_id, agent_session, tool, mode, served_bytes, source_bytes) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            rusqlite::params![u.user, u.session, u.tool, u.mode, u.served, u.source],
        )?;
        Ok(())
    });
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct UsageStats {
    pub calls: i64,
    pub served: i64,
    pub source: i64,
    pub saved_ratio: f64,
    /// Calls per tool, most used first.
    pub by_tool: Map<String, Value>,
    pub reuse: i64,
}

/// Calls over the last `since_days`; `saved_ratio` is 1 - served/source; `reuse` counts the repeat calls: calls a user made
/// after their first one on the same UTC day.
pub fn usage_stats(store: &Store, since_days: f64) -> Result<UsageStats> {
    let since = format!("-{since_days} days");
    store.read(|c| {
        let cutoff = "strftime('%Y-%m-%dT%H:%M:%fZ','now', ?1)";
        let (calls, served, source) = c.query_row(
            &format!("SELECT count(*), coalesce(sum(served_bytes), 0), coalesce(sum(source_bytes), 0) FROM usage WHERE at >= {cutoff}"),
            [&since],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?)),
        )?;
        let mut by_tool = Map::new();
        let mut st = c.prepare(&format!("SELECT tool, count(*) AS n FROM usage WHERE at >= {cutoff} GROUP BY tool ORDER BY n DESC, tool"))?;
        for row in st.query_map([&since], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))? {
            let (tool, n) = row?;
            by_tool.insert(tool, Value::from(n));
        }
        let reuse = c.query_row(
            &format!("SELECT coalesce(sum(n - 1), 0) FROM (SELECT count(*) AS n FROM usage WHERE at >= {cutoff} GROUP BY user_id, substr(at, 1, 10))"),
            [&since],
            |r| r.get::<_, i64>(0),
        )?;
        let saved_ratio = if source > 0 { 1.0 - served as f64 / source as f64 } else { 0.0 };
        Ok(UsageStats { calls, served, source, saved_ratio, by_tool, reuse })
    })
}
