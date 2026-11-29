//! plugin/core/events/record.ts: records what a hook event carries that no other handler keeps: a shell command with its exit code, a context
//! compaction, and (at Stop) the last paragraph of the agent's answer. Runs beside the event's own handler and independently of the event
//! the adapter names, so an event the handlers ignore can still be journaled. Silent in an unenrolled folder.
use crate::adapters::AgentAdapter;
use crate::events::session_start::NO_SESSION;
use crate::session_log::{
    cut, last_paragraph, record_at_cwd, to_record, RawRecord, RecordKind, SessionRecord,
};
use ctxhub_core::error_line::error_line_of;
use serde_json::Value;

pub fn record_signals(a: &AgentAdapter, input: &Value, at_stop: bool) {
    let mut recs: Vec<SessionRecord> = vec![];
    if let Some(cmd) = if at_stop { None } else { a.command(input) } {
        let rec = to_record(
            RecordKind::Command,
            RawRecord {
                text: Some(cmd.command.clone()),
                exit_code: cmd.exit_code,
                ..Default::default()
            },
        );
        // a failed command carries the line that names its error, so a later session can match the same error; the hub masks it
        let line = if cmd.exit_code.is_some_and(|c| c != 0) {
            error_line_of(&a.error_text(input).unwrap_or_default())
        } else {
            None
        };
        if let Some(mut rec) = rec {
            if let Some(line) = line {
                rec.text = Some(cut(&format!("{}\n{line}", rec.text.unwrap_or_default())));
            }
            recs.push(rec);
        }
    }
    if let Some(summary) = if at_stop { None } else { a.compaction(input) } {
        recs.extend(to_record(RecordKind::Compaction, RawRecord::text(&summary)));
    }
    if let Some(answer) = if at_stop { a.conclusion(input) } else { None } {
        recs.extend(to_record(
            RecordKind::Conclusion,
            RawRecord::text(&last_paragraph(&answer)),
        ));
    }
    let session_id = Some(a.session_id(input))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| NO_SESSION.to_string());
    record_at_cwd(&a.cwd(input), &session_id, recs);
}
