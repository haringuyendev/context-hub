//! The hook entry (plugin/hooks/hook.ts): reads the event the agent hands over on stdin, names it canonically through the agent's adapter and
//! runs the handler of that event beside the session log and the live-session note. A hook must never break the session: every failure
//! ends in no output and exit 0. It starts no async runtime and opens no database.
use crate::adapters::{adapter, CanonicalEvent};
use crate::events::prompt::on_prompt;
use crate::events::record::record_signals;
use crate::events::sandbox::{on_post_tool, on_tool_pre};
use crate::events::session_end::{on_session_end, run_session_end_job};
use crate::events::session_start::{on_session_start, run_index_job};
use crate::session_log::set_agent;
use crate::session_track::track_session;
use serde_json::Value;
use std::io::{Read, Write};
use std::process::ExitCode;
use std::time::Duration;

/// What a hook prints and the exit code it ends with.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HookOutput {
    pub stdout: String,
    pub exit: i32,
}

/// Whole-run budget: the hub is down or slow, the hook still ends before the 2 seconds R17 allows.
const BUDGET: Duration = Duration::from_millis(1700);

/// Runs `f` and turns a panic into the type's empty value: a hook must never break the session, so a panic ends in no output and exit 0.
pub fn guard<T: Default>(f: impl FnOnce() -> T) -> T {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or_default()
}

/// Silences the default panic message (stderr shows as a hook error) for the entry points of the hooks.
pub fn silence_panics() {
    std::panic::set_hook(Box::new(|_| {}));
}

/// One event for agent: the text on stdout (the handler's, with a newline) and exit 0.
pub fn run(agent: &str, stdin: &str) -> HookOutput {
    HookOutput {
        stdout: out_of(agent, stdin).map(|o| o + "\n").unwrap_or_default(),
        exit: 0,
    }
}

fn out_of(agent: &str, stdin: &str) -> Option<String> {
    let a = adapter(agent)?;
    set_agent(a.id);
    let input: Value =
        serde_json::from_str(if stdin.trim().is_empty() { "{}" } else { stdin }).ok()?;
    let event = a.event_of(&input);
    // the session log is written beside the handler: commands and compactions are no event of their own, and a failure here costs nothing;
    // ...and so is the note of which session is live here, which hub_resume reads
    let out = std::thread::scope(|s| {
        let beside = s.spawn(|| {
            record_signals(a, &input, false);
            track_session(a, &input, event);
        });
        let out = match event {
            Some(CanonicalEvent::START) => on_session_start(a, &input),
            Some(CanonicalEvent::Prompt) => on_prompt(a, &input),
            Some(CanonicalEvent::Tool) => on_post_tool(a, &input),
            Some(CanonicalEvent::ToolPre) => on_tool_pre(a, &input),
            Some(CanonicalEvent::SessionEnd) => on_session_end(a, &input),
            _ => None,
        };
        let _ = beside.join();
        out
    });
    out.filter(|o| !o.is_empty())
}

/// \`ctxhub hook\`: the words after it.
pub struct HookArgs {
    pub agent: Option<String>,
    /// \`--index-job <root> <head>\`: the detached process the session-start hook starts.
    pub index_job: Vec<String>,
    /// \`--session-end-job <cwd> <session> [<agent>]\`: the detached process the session-end hook starts.
    pub session_end_job: Vec<String>,
}

pub fn cli(args: HookArgs) -> ExitCode {
    silence_panics();
    if let [root, head] = args.index_job.as_slice() {
        guard(|| run_index_job(root, head)); // a job has no budget
        return ExitCode::SUCCESS;
    }
    if let [cwd, session, rest @ ..] = args.session_end_job.as_slice() {
        guard(|| run_session_end_job(cwd, session, rest.first().map(String::as_str)));
        return ExitCode::SUCCESS;
    }
    std::thread::spawn(|| {
        std::thread::sleep(BUDGET);
        std::process::exit(0);
    });
    let mut stdin = String::new();
    let _ = std::io::stdin().read_to_string(&mut stdin);
    let out = guard(|| run(args.agent.as_deref().unwrap_or(""), &stdin));
    let mut stdout = std::io::stdout();
    let _ = stdout.write_all(out.stdout.as_bytes());
    let _ = stdout.flush();
    ExitCode::SUCCESS
}
