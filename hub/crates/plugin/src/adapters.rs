//! Everything that knows one agent's hook vocabulary (plugin/core/adapters.ts); the handlers in `events/` see only canonical events. Output
//! shapes are the ones verified in docs/hook-contract.md.
use crate::events::search::{glob_term, regex_term, search_term};
use crate::session_log::last_assistant_text;
use crate::tool_text::response_text;
use regex::Regex;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::sync::LazyLock;

/// The sandbox's tool names (plugin/core/sandbox-policy.ts); Task 23 owns the sandbox and keeps these in step with ctxhub-server.
pub const EXEC_TOOL: &str = "mcp__plugin_context-hub_context-hub__hub_exec";
pub const BATCH_TOOL: &str = "mcp__plugin_context-hub_context-hub__hub_batch";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CanonicalEvent {
    SessionStart,
    Prompt,
    Tool,
    ToolPre,
    Stop,
    SessionEnd,
}

impl CanonicalEvent {
    /// The start of a session; the handlers in `events/` name events through this so only this file spells the agents' hook words.
    pub const START: CanonicalEvent = CanonicalEvent::SessionStart;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TouchKind {
    Read,
    Edit,
}

/// `line`/`end_line` only for an agent whose tool event says where the edit landed (1-based, the new file).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolTouch {
    pub kind: TouchKind,
    pub path: String,
    pub line: Option<i64>,
    pub end_line: Option<i64>,
}

/// The shell command a tool event ran, with its exit code when the event carries one (after the command ran).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandRun {
    pub command: String,
    pub exit_code: Option<i64>,
}

/// A PreToolUse input normalised into the Bash/Read shape `decide_pre` expects.
#[derive(Debug, Clone, PartialEq)]
pub struct PreTool {
    pub tool: String,
    pub input: Value,
}

/// What `AgentAdapter::pre_tool` says about a PreToolUse input.
#[derive(Debug, Clone, PartialEq)]
pub enum PreToolShape {
    /// The agent already uses Claude Code's shape: read the input as it is.
    AsIs,
    /// Normalised.
    Normalised(PreTool),
    /// A tool the sandbox has nothing to say about.
    Other,
}

/// The arguments of the replacement `hub_exec` call shown in a PreToolUse denial.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExecArgs {
    pub language: String,
    pub code: String,
    pub cwd: String,
    pub intent: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Agent {
    ClaudeCode,
    Codex,
    Antigravity,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AgentAdapter {
    pub id: &'static str,
    agent: Agent,
}

pub static ADAPTERS: [AgentAdapter; 3] = [
    AgentAdapter {
        id: "claude-code",
        agent: Agent::ClaudeCode,
    },
    AgentAdapter {
        id: "codex",
        agent: Agent::Codex,
    },
    AgentAdapter {
        id: "antigravity",
        agent: Agent::Antigravity,
    },
];

/// The adapter of agent `id`.
pub fn adapter(id: &str) -> Option<&'static AgentAdapter> {
    ADAPTERS.iter().find(|a| a.id == id)
}

// ---- reading a hook input like JavaScript's `input?.a?.b` ----

fn at<'a>(v: &'a Value, path: &[&str]) -> &'a Value {
    path.iter()
        .fold(v, |v, k| v.get(*k).unwrap_or(&Value::Null))
}

fn text(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}

fn t<'a>(v: &'a Value, path: &[&str]) -> &'a str {
    text(at(v, path))
}

/// `Number.isInteger`.
fn int(v: &Value) -> Option<i64> {
    v.as_i64().or_else(|| {
        v.as_f64()
            .filter(|f| f.fract() == 0.0 && f.is_finite())
            .map(|f| f as i64)
    })
}

/// JavaScript truthiness of a hook input field.
fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0),
        Value::String(s) => !s.is_empty(),
        _ => true,
    }
}

/// The JSON object a local tool answered with (its `tool_response` text); None when the reply is not one.
fn reply_json(response: &Value) -> Option<Value> {
    serde_json::from_str::<Value>(&response_text(response))
        .ok()
        .filter(Value::is_object)
}

/// The first and last new-file line that a Claude Code `structuredPatch` (unified hunks) added or removed; None without hunks.
fn changed_range(patch: &Value) -> Option<(i64, i64)> {
    let (mut lo, mut hi) = (i64::MAX, 0i64);
    for h in patch.as_array()? {
        let Some(mut n) = int(&h["newStart"]) else {
            continue;
        };
        let Some(lines) = h.get("lines").and_then(Value::as_array) else {
            continue;
        };
        for l in lines {
            match l.as_str().and_then(|s| s.chars().next()) {
                Some('+') => {
                    lo = lo.min(n);
                    hi = hi.max(n);
                    n += 1;
                }
                Some('-') => {
                    // a removal sits at the line that took its place
                    lo = lo.min(n);
                    hi = hi.max(n);
                }
                _ => n += 1,
            }
        }
    }
    (hi > 0).then_some((lo, hi))
}

/// `Exit code: N` (Codex's shell output, Claude Code's failure text) as a number.
fn exit_code_in(v: &Value) -> Option<i64> {
    static RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)Exit code:?\s*(-?[0-9]+)").unwrap());
    RE.captures(v.as_str()?)?.get(1)?.as_str().parse().ok()
}

/// Claude Code's `last_assistant_message`, else the end of the transcript file.
fn final_answer(input: &Value) -> Option<String> {
    Some(t(input, &["last_assistant_message"]).to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| last_assistant_text(t(input, &["transcript_path"])))
}

fn compaction_text(input: &Value) -> Option<String> {
    let name = t(input, &["hook_event_name"]);
    if name != "PreCompact" && name != "PostCompact" {
        return None;
    }
    [
        t(input, &["compact_summary"]),
        t(input, &["summary"]),
        t(input, &["custom_instructions"]),
    ]
    .into_iter()
    .find(|s| !s.is_empty())
    .map(String::from)
    .or_else(|| {
        Some(t(input, &["trigger"]))
            .filter(|s| !s.is_empty())
            .map(|s| format!("compaction: {s}"))
    })
}

fn compacted_start(input: &Value) -> bool {
    t(input, &["hook_event_name"]) == "SessionStart" && t(input, &["source"]) == "compact"
}

fn common_event(name: &str) -> Option<CanonicalEvent> {
    Some(match name {
        "SessionStart" => CanonicalEvent::SessionStart,
        "UserPromptSubmit" => CanonicalEvent::Prompt,
        "PostToolUse" | "PostToolUseFailure" => CanonicalEvent::Tool, // a failed shell command: no file touch, but the error may have a known fix
        "Stop" => CanonicalEvent::Stop,
        "SessionEnd" => CanonicalEvent::SessionEnd,
        _ => return None,
    })
}

fn context_event(event: CanonicalEvent) -> Option<&'static str> {
    match event {
        CanonicalEvent::SessionStart => Some("SessionStart"),
        CanonicalEvent::Prompt => Some("UserPromptSubmit"),
        CanonicalEvent::Tool => Some("PostToolUse"),
        _ => None,
    }
}

fn touch_kind(tool: &str) -> Option<TouchKind> {
    match tool {
        "Read" => Some(TouchKind::Read),
        "Edit" | "Write" => Some(TouchKind::Edit),
        _ => None,
    }
}

fn hook_output(name: &str, body: &str) -> String {
    json!({"hookSpecificOutput": {"hookEventName": name, "additionalContext": body}}).to_string()
}

// ---- Codex: `apply_patch` can touch several files; a shell `apply_patch <<EOF` heredoc only fires PreToolUse ----

static PATCH_FILE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\*\*\* (?:Add File|Update File|Delete File|Move to): (.+)$").unwrap()
});
static SHELL_PATCH: LazyLock<fancy_regex::Regex> = LazyLock::new(|| {
    fancy_regex::Regex::new(r#"^\s*apply_patch\s*<<-?\s*(['"]?)([A-Za-z_][A-Za-z0-9_]*)\1[^\n]*\n"#)
        .unwrap()
});

/// The patch text of an `apply_patch` call (an edit), or of a shell command running one through a heredoc, read up to the heredoc's
/// terminator line. The heredoc is seen before it runs and may be refused, so its files count as touched (`read`), not edited: a patch that
/// did run reaches the note through git's dirty-file comparison.
fn codex_patch(input: &Value) -> (String, TouchKind) {
    let name = t(input, &["tool_name"]);
    let command = t(input, &["tool_input", "command"]);
    if name == "apply_patch" {
        return (command.to_string(), TouchKind::Edit);
    }
    let head = if name == "Bash" {
        SHELL_PATCH.captures(command).ok().flatten()
    } else {
        None
    };
    let Some(head) = head else {
        return (String::new(), TouchKind::Read);
    };
    let delimiter = head.get(2).map(|m| m.as_str()).unwrap_or("");
    let body: Vec<&str> = command[head.get(0).map_or(0, |m| m.end())..]
        .split('\n')
        .collect();
    let end = body
        .iter()
        .position(|l| l.strip_suffix('\r').unwrap_or(l).trim() == delimiter);
    (
        body[..end.unwrap_or(body.len())].join("\n"),
        TouchKind::Read,
    )
}

// ---- Antigravity CLI `agy`: camelCase fields, no prompt or session-end hook, tool hooks cannot add context ----

fn agy_kind(tool: &str) -> Option<TouchKind> {
    match tool {
        "read_file" => Some(TouchKind::Read),
        "edit_file" | "write_file" => Some(TouchKind::Edit),
        _ => None,
    }
}

impl AgentAdapter {
    pub fn event_of(&self, input: &Value) -> Option<CanonicalEvent> {
        match self.agent {
            Agent::ClaudeCode => match t(input, &["hook_event_name"]) {
                "PreToolUse" => Some(CanonicalEvent::ToolPre), // only Claude Code gets PreToolUse as its own event (the sandbox refusal)
                name => common_event(name),
            },
            Agent::Codex => {
                let name = t(input, &["hook_event_name"]);
                let event = if name == "PreToolUse" {
                    Some(CanonicalEvent::Tool)
                } else {
                    common_event(name)
                };
                // PreToolUse only for the shell heredoc: the apply_patch tool itself is seen on PostToolUse
                if name == "PreToolUse"
                    && (t(input, &["tool_name"]) != "Bash" || codex_patch(input).0.is_empty())
                {
                    return None;
                }
                // the shell is on PostToolUse for its command record only; its heredoc patch was already seen on PreToolUse
                if name == "PostToolUse" && t(input, &["tool_name"]) == "Bash" {
                    return self.search(input).map(|_| CanonicalEvent::Tool);
                }
                event
            }
            Agent::Antigravity => match t(input, &["hookEventName"]) {
                "SessionStart" => Some(CanonicalEvent::SessionStart),
                "PreInvocation" => (int(at(input, &["invocationNum"])) == Some(0))
                    .then_some(CanonicalEvent::Prompt),
                "PreToolUse" => Some(CanonicalEvent::ToolPre),
                "PostToolUse" => self.tool(input).map(|_| CanonicalEvent::Tool),
                "Stop" => Some(CanonicalEvent::Stop),
                _ => None,
            },
        }
    }

    pub fn session_id(&self, input: &Value) -> String {
        match self.agent {
            Agent::Antigravity => t(input, &["conversationId"]).to_string(),
            _ => t(input, &["session_id"]).to_string(),
        }
    }

    pub fn cwd(&self, input: &Value) -> String {
        match self.agent {
            Agent::Antigravity => {
                let own = t(input, &["cwd"]);
                if own.is_empty() {
                    text(
                        at(input, &["workspacePaths"])
                            .get(0)
                            .unwrap_or(&Value::Null),
                    )
                    .to_string()
                } else {
                    own.to_string()
                }
            }
            _ => t(input, &["cwd"]).to_string(),
        }
    }

    pub fn prompt(&self, input: &Value) -> String {
        match self.agent {
            Agent::Antigravity => t(input, &["lastUserInput"]).to_string(),
            _ => t(input, &["prompt"]).to_string(),
        }
    }

    /// The file a tool event read or edited; None for any other event.
    pub fn tool(&self, input: &Value) -> Option<ToolTouch> {
        match self.agent {
            Agent::ClaudeCode => {
                if t(input, &["hook_event_name"]) == "PostToolUseFailure" {
                    return None; // a failed tool changed nothing
                }
                let kind = touch_kind(t(input, &["tool_name"]))?;
                let path = t(input, &["tool_input", "file_path"]);
                if path.is_empty() {
                    return None;
                }
                let range = if kind == TouchKind::Edit {
                    changed_range(at(input, &["tool_response", "structuredPatch"]))
                } else {
                    None
                };
                Some(ToolTouch {
                    kind,
                    path: path.to_string(),
                    line: range.map(|r| r.0),
                    end_line: range.map(|r| r.1),
                })
            }
            Agent::Codex => self.tools(input).into_iter().next(),
            Agent::Antigravity => {
                if truthy(at(input, &["error"])) {
                    return None; // a failed tool changed nothing; `error` is "" when it worked
                }
                let kind = agy_kind(t(input, &["toolCall", "name"]))?;
                let path = t(input, &["toolCall", "args", "Path"]);
                std::path::Path::new(path).is_absolute().then(|| ToolTouch {
                    kind,
                    path: path.to_string(),
                    line: None,
                    end_line: None,
                })
            }
        }
    }

    /// For agents whose one tool event can touch several files; for the others, the one `tool`.
    pub fn tools(&self, input: &Value) -> Vec<ToolTouch> {
        if self.agent != Agent::Codex {
            return self.tool(input).into_iter().collect();
        }
        let (patch, kind) = codex_patch(input);
        let mut touches: Vec<ToolTouch> = vec![];
        for line in patch.split('\n') {
            let path = PATCH_FILE
                .captures(line.strip_suffix('\r').unwrap_or(line))
                .and_then(|c| c.get(1))
                .map(|m| m.as_str().trim().to_string());
            if let Some(path) = path.filter(|p| !p.is_empty()) {
                if !touches.iter().any(|t| t.path == path) {
                    touches.push(ToolTouch {
                        kind,
                        path,
                        line: None,
                        end_line: None,
                    }); // a delete is an edit too
                }
            }
        }
        touches
    }

    /// What the agent expects on stdout to receive `body` as extra context; "" when the event has no such channel. `input`, when given,
    /// is the hook input, for agents whose tool context depends on which hook fired.
    pub fn context(&self, event: CanonicalEvent, body: &str, input: Option<&Value>) -> String {
        let name_in = |v: &str| input.is_some_and(|i| t(i, &["hook_event_name"]) == v);
        match self.agent {
            Agent::ClaudeCode => {
                let name = if event == CanonicalEvent::Tool && name_in("PostToolUseFailure") {
                    Some("PostToolUseFailure")
                } else {
                    context_event(event)
                };
                name.map(|n| hook_output(n, body)).unwrap_or_default()
            }
            Agent::Codex => {
                let name = if event == CanonicalEvent::Tool && name_in("PreToolUse") {
                    Some("PreToolUse")
                } else {
                    context_event(event)
                };
                name.map(|n| hook_output(n, body)).unwrap_or_default()
            }
            Agent::Antigravity => match event {
                CanonicalEvent::SessionStart | CanonicalEvent::Prompt => {
                    json!({"injectSteps": [{"systemMessage": {"systemMessage": body}}]}).to_string()
                }
                _ => String::new(),
            },
        }
    }

    /// What the agent expects on stdout to keep going for `reason`.
    pub fn block(&self, reason: &str) -> String {
        match self.agent {
            Agent::Antigravity => json!({"decision": "continue", "reason": reason}).to_string(),
            _ => json!({"decision": "block", "reason": reason}).to_string(),
        }
    }

    /// What the agent expects on stdout to refuse a tool call for `reason` (the model sees the reason); None when the agent has no such channel.
    pub fn deny(&self, reason: &str) -> Option<String> {
        match self.agent {
            Agent::ClaudeCode => Some(json!({"hookSpecificOutput": {"hookEventName": "PreToolUse", "permissionDecision": "deny", "permissionDecisionReason": reason}}).to_string()),
            Agent::Codex => None,
            Agent::Antigravity => Some(json!({"decision": "deny", "reason": reason}).to_string()),
        }
    }

    /// Normalises a PreToolUse input into the Bash/Read shape `decide_pre` expects.
    pub fn pre_tool(&self, input: &Value) -> PreToolShape {
        if self.agent != Agent::Antigravity {
            return PreToolShape::AsIs;
        }
        let args = at(input, &["toolCall", "args"]);
        match t(input, &["toolCall", "name"]) {
            "run_command" => PreToolShape::Normalised(PreTool {
                tool: "Bash".into(),
                input: json!({"command": t(args, &["CommandLine"])}),
            }),
            "read_file" => {
                let first = |keys: &[&str]| {
                    keys.iter()
                        .map(|k| at(args, &[k]))
                        .find(|v| !v.is_null())
                        .cloned()
                        .unwrap_or(Value::Null)
                };
                PreToolShape::Normalised(PreTool {
                    tool: "Read".into(),
                    input: json!({"file_path": t(args, &["Path"]), "offset": first(&["StartLine", "ByteOffset"]), "limit": first(&["EndLine"])}),
                })
            }
            _ => PreToolShape::Other,
        }
    }

    /// Formats the replacement `hub_exec` call shown in a PreToolUse denial.
    pub fn exec_call(&self, args: &ExecArgs) -> String {
        let a = json!({"language": args.language, "code": args.code, "cwd": args.cwd, "intent": args.intent});
        match self.agent {
            Agent::Antigravity => format!(
                "call_mcp_tool({})",
                json!({"ServerName": "ctxhub_context-hub", "ToolName": "hub_exec", "Arguments": a})
            ),
            _ => format!("{EXEC_TOOL}({a})"),
        }
    }

    /// Whether the agent can have a tool's output replaced (the TS `withOutput` member).
    pub fn can_replace_output(&self) -> bool {
        self.agent == Agent::ClaudeCode
    }

    /// The tool event's stdout (`context`, or None) with the tool's output replaced by `output`; None when the agent cannot replace outputs
    /// (only an MCP tool's output can be replaced on Claude Code, docs/hook-contract.md row 11).
    pub fn with_output(&self, context: Option<&str>, output: &str) -> Option<String> {
        if self.agent != Agent::ClaudeCode {
            return None;
        }
        // an unreadable context is dropped, the replacement still goes out
        let mut body = context
            .and_then(|c| serde_json::from_str::<Value>(c).ok())
            .filter(|b| truthy(&b["hookSpecificOutput"]));
        let mut b = body
            .take()
            .unwrap_or_else(|| json!({"hookSpecificOutput": {"hookEventName": "PostToolUse"}}));
        b["hookSpecificOutput"]["updatedMCPToolOutput"] = json!(output);
        Some(b.to_string())
    }

    /// For agents whose stop hook says by its own fields that this stop follows a forced continuation; None when the agent has no such
    /// field (the stop hook then reads `stop_hook_active`).
    pub fn stop_continued(&self, input: &Value) -> Option<bool> {
        (self.agent == Agent::Antigravity)
            .then(|| int(at(input, &["executionNum"])).is_some_and(|n| n > 0))
    }

    /// The shell command a tool event ran, with its exit code when the event carries one (after the command ran); None for any other event.
    pub fn command(&self, input: &Value) -> Option<CommandRun> {
        match self.agent {
            Agent::ClaudeCode => claude_command(input),
            Agent::Codex => {
                if t(input, &["hook_event_name"]) != "PostToolUse"
                    || t(input, &["tool_name"]) != "Bash"
                {
                    return None;
                }
                let command = t(input, &["tool_input", "command"]);
                (!command.is_empty()).then(|| CommandRun {
                    command: command.to_string(),
                    exit_code: exit_code_in(at(input, &["tool_response"])),
                })
            }
            Agent::Antigravity => {
                if t(input, &["hookEventName"]) != "PostToolUse"
                    || truthy(at(input, &["error"]))
                    || t(input, &["toolCall", "name"]) != "run_command"
                {
                    return None;
                }
                let command = t(input, &["toolCall", "args", "CommandLine"]);
                (!command.is_empty()).then(|| CommandRun {
                    command: command.to_string(),
                    exit_code: None,
                }) // the hook input has no exit code
            }
        }
    }

    /// The text a failed shell command printed (its error output), for the error line; None for any other event. Never stored.
    pub fn error_text(&self, input: &Value) -> Option<String> {
        match self.agent {
            Agent::ClaudeCode => {
                if t(input, &["hook_event_name"]) != "PostToolUseFailure"
                    || t(input, &["tool_name"]) != "Bash"
                    || at(input, &["is_interrupt"]) == &json!(true)
                {
                    return None;
                }
                [t(input, &["error"]), t(input, &["tool_response", "stderr"])]
                    .into_iter()
                    .find(|s| !s.is_empty())
                    .map(String::from)
            }
            Agent::Codex => {
                if t(input, &["hook_event_name"]) != "PostToolUse"
                    || t(input, &["tool_name"]) != "Bash"
                {
                    return None;
                }
                let r = at(input, &["tool_response"]);
                let s = match r {
                    Value::String(s) => s.as_str(),
                    _ => [t(r, &["stderr"]), t(r, &["output"])]
                        .into_iter()
                        .find(|s| !s.is_empty())
                        .unwrap_or(""),
                };
                (!s.is_empty()).then(|| s.to_string())
            }
            Agent::Antigravity => None,
        }
    }

    /// The name a search the agent ran itself looks for (shell grep/rg/find, or a search tool); None for any other event.
    pub fn search(&self, input: &Value) -> Option<String> {
        match self.agent {
            Agent::ClaudeCode => {
                if t(input, &["hook_event_name"]) != "PostToolUse" {
                    return None;
                }
                match t(input, &["tool_name"]) {
                    "Bash" => search_term(t(input, &["tool_input", "command"])),
                    "Grep" => regex_term(t(input, &["tool_input", "pattern"])),
                    "Glob" => glob_term(t(input, &["tool_input", "pattern"])),
                    _ => None,
                }
            }
            Agent::Codex => {
                if t(input, &["hook_event_name"]) != "PostToolUse"
                    || t(input, &["tool_name"]) != "Bash"
                {
                    return None;
                }
                search_term(t(input, &["tool_input", "command"]))
            }
            Agent::Antigravity => {
                // recognised for completeness; with no tool context the hook adds nothing
                if t(input, &["hookEventName"]) != "PostToolUse"
                    || truthy(at(input, &["error"]))
                    || t(input, &["toolCall", "name"]) != "run_command"
                {
                    return None;
                }
                search_term(t(input, &["toolCall", "args", "CommandLine"]))
            }
        }
    }

    /// The agent's last answer of the turn, at Stop (from the event or its transcript); None when the agent gives none.
    pub fn conclusion(&self, input: &Value) -> Option<String> {
        (self.agent != Agent::Antigravity)
            .then(|| final_answer(input))
            .flatten() // agy: Stop carries no answer, and the transcript format is not in the hook contract
    }

    /// The summary (or, failing that, the instructions) of a context compaction; None for any other event.
    pub fn compaction(&self, input: &Value) -> Option<String> {
        (self.agent != Agent::Antigravity)
            .then(|| compaction_text(input))
            .flatten()
    }

    /// True when a session-start event is the start that follows a context compaction.
    pub fn compacted(&self, input: &Value) -> bool {
        self.agent != Agent::Antigravity && compacted_start(input)
    }

    /// False for an agent whose tool hook has no way to hand context to the model: the tool event then only records.
    pub fn tool_context(&self) -> bool {
        self.agent != Agent::Antigravity
    }
}

fn claude_command(input: &Value) -> Option<CommandRun> {
    let name = t(input, &["hook_event_name"]);
    let tool = t(input, &["tool_name"]);
    // the sandbox runs count as commands, but the journal never keeps their code: a label (`hub_exec shell <id>`, `hub_batch: <labels>`)
    // and the exit code from the reply
    if tool == EXEC_TOOL && name == "PostToolUse" {
        let code = t(input, &["tool_input", "code"]);
        if t(input, &["tool_input", "language"]) != "shell" || code.is_empty() {
            return None;
        }
        let reply = reply_json(at(input, &["tool_response"])).unwrap_or(Value::Null);
        let id = t(&reply, &["id"]);
        // a short fingerprint of the code keeps different scripts apart as open-error keys; the code itself is never kept
        let fp: String = Sha256::digest(code.as_bytes())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
            .chars()
            .take(8)
            .collect();
        let label = format!(
            "hub_exec shell [{fp}]{}",
            if id.is_empty() {
                String::new()
            } else {
                format!(" #{id}")
            }
        );
        return Some(CommandRun {
            command: label,
            exit_code: int(at(&reply, &["exit_code"])),
        });
    }
    if tool == BATCH_TOOL && name == "PostToolUse" {
        let labels: Vec<String> = at(input, &["tool_input", "commands"])
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|c| t(c, &["label"]).trim().to_string())
                    .filter(|l| !l.is_empty())
                    .collect()
            })
            .unwrap_or_default();
        if labels.is_empty() {
            return None;
        }
        let command = format!("hub_batch: {}", labels.join(", "));
        let reply = reply_json(at(input, &["tool_response"])).unwrap_or(Value::Null);
        let rows: Vec<Value> = at(&reply, &["commands"])
            .as_array()
            .cloned()
            .unwrap_or_default();
        if rows.is_empty() || !rows.iter().all(|r| int(at(r, &["exit_code"])).is_some()) {
            return Some(CommandRun {
                command,
                exit_code: None,
            });
        }
        let first_failed = rows
            .iter()
            .filter_map(|r| int(at(r, &["exit_code"])))
            .find(|c| *c != 0);
        return Some(CommandRun {
            command,
            exit_code: Some(first_failed.unwrap_or(0)),
        });
    }
    if tool != "Bash" || (name != "PostToolUse" && name != "PostToolUseFailure") {
        return None;
    }
    let command = t(input, &["tool_input", "command"]);
    if command.is_empty() {
        return None;
    }
    let r = at(input, &["tool_response"]);
    let code = [at(r, &["exit_code"]), at(r, &["exitCode"])]
        .into_iter()
        .find_map(int)
        .or_else(|| exit_code_in(at(input, &["error"])))
        .or_else(|| exit_code_in(r));
    // PostToolUse runs only when the command succeeded; a failure arrives as PostToolUseFailure (its text may omit the code: still
    // non-zero, except an interrupt, which has no exit code)
    if let Some(code) = code {
        return Some(CommandRun {
            command: command.to_string(),
            exit_code: Some(code),
        });
    }
    if name == "PostToolUse" {
        return Some(CommandRun {
            command: command.to_string(),
            exit_code: Some(0),
        });
    }
    let interrupt = at(input, &["is_interrupt"]) == &json!(true);
    Some(CommandRun {
        command: command.to_string(),
        exit_code: if interrupt { None } else { Some(1) },
    })
}
