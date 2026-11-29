//! Port of tests/plugin-adapters.test.ts
use ctxhub_plugin::adapters::{adapter, CanonicalEvent, ToolTouch, TouchKind, ADAPTERS};
use serde_json::{json, Value};
use std::path::Path;

fn claude() -> &'static ctxhub_plugin::adapters::AgentAdapter {
    adapter("claude-code").unwrap()
}

const BANNED: [&str; 5] = [
    r"\bSessionStart\b",
    r"\bUserPromptSubmit\b",
    r"\bPostToolUse\b",
    "\"Read\"",
    "\"Edit\"",
];

fn banned_in_events() -> (usize, Vec<(String, String)>) {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("src")
        .join("events");
    let files: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "rs"))
        .collect();
    let mut hits = vec![];
    for f in &files {
        let src = std::fs::read_to_string(f).unwrap();
        for b in BANNED {
            if regex::Regex::new(b).unwrap().is_match(&src) {
                hits.push((f.display().to_string(), b.to_string()));
            }
        }
    }
    (files.len(), hits)
}

#[test]
fn adapter_table_has_claude_code_only_and_core_events_import_no_claude_event_or_tool_names() {
    assert_eq!(
        ADAPTERS.iter().map(|a| a.id).collect::<Vec<_>>(),
        ["claude-code", "codex", "antigravity"]
    );
    assert_eq!(claude().id, "claude-code");
    let (n, hits) = banned_in_events();
    assert!(n >= 2, "{n} files in src/events");
    assert!(hits.is_empty(), "{hits:?}");
}

#[test]
fn maps_claude_code_hook_names_to_canonical_events() {
    let of = |name: &str| claude().event_of(&json!({ "hook_event_name": name }));
    assert_eq!(of("SessionStart"), Some(CanonicalEvent::SessionStart));
    assert_eq!(of("UserPromptSubmit"), Some(CanonicalEvent::Prompt));
    assert_eq!(of("PostToolUse"), Some(CanonicalEvent::Tool));
    assert_eq!(of("Stop"), Some(CanonicalEvent::Stop));
    assert_eq!(of("SessionEnd"), Some(CanonicalEvent::SessionEnd));
    assert_eq!(of("Notification"), None);
    assert_eq!(claude().event_of(&Value::Null), None);
    assert_eq!(claude().event_of(&json!({})), None);
}

#[test]
fn reads_session_cwd_prompt_and_tool_from_the_hook_input() {
    let c = claude();
    assert_eq!(c.session_id(&json!({"session_id": "abc"})), "abc");
    assert_eq!(c.session_id(&json!({})), "");
    assert_eq!(c.cwd(&json!({"cwd": "/x"})), "/x");
    assert_eq!(c.cwd(&json!({})), "");
    assert_eq!(c.prompt(&json!({"prompt": "hi"})), "hi");
    assert_eq!(c.prompt(&json!({})), "");
    let touch = |kind, path: &str| {
        Some(ToolTouch {
            kind,
            path: path.to_string(),
            line: None,
            end_line: None,
        })
    };
    assert_eq!(
        c.tool(&json!({"tool_name": "Read", "tool_input": {"file_path": "/r/a.cs"}})),
        touch(TouchKind::Read, "/r/a.cs")
    );
    assert_eq!(
        c.tool(&json!({"tool_name": "Edit", "tool_input": {"file_path": "/r/a.cs"}})),
        touch(TouchKind::Edit, "/r/a.cs")
    );
    assert_eq!(
        c.tool(&json!({"tool_name": "Write", "tool_input": {"file_path": "/r/b.cs"}})),
        touch(TouchKind::Edit, "/r/b.cs")
    );
    assert_eq!(
        c.tool(&json!({"tool_name": "ToolSearch", "tool_input": {}})),
        None
    );
    assert_eq!(
        c.tool(&json!({"tool_name": "Read", "tool_input": {}})),
        None
    );
}

#[test]
fn context_and_block_use_the_shapes_task_1_verified() {
    let c = claude();
    let parse = |s: String| serde_json::from_str::<Value>(&s).unwrap();
    assert_eq!(
        parse(c.context(CanonicalEvent::SessionStart, "x", None)),
        json!({"hookSpecificOutput": {"hookEventName": "SessionStart", "additionalContext": "x"}})
    );
    assert_eq!(
        parse(c.context(CanonicalEvent::Prompt, "y", None)),
        json!({"hookSpecificOutput": {"hookEventName": "UserPromptSubmit", "additionalContext": "y"}})
    );
    assert_eq!(
        parse(c.context(CanonicalEvent::Tool, "z", None)),
        json!({"hookSpecificOutput": {"hookEventName": "PostToolUse", "additionalContext": "z"}})
    );
    assert_eq!(
        parse(c.block("vì sao")),
        json!({"decision": "block", "reason": "vì sao"})
    );
}

// Beyond the TS case list: the parts of the adapters Task 21 and 23 lean on, pinned against the TS behaviour.

#[test]
fn claude_code_reads_commands_errors_and_searches() {
    let c = claude();
    let bash = |extra: Value| {
        let mut v = json!({"hook_event_name": "PostToolUse", "tool_name": "Bash", "tool_input": {"command": "dotnet build"}});
        v.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        v
    };
    let run = c
        .command(&bash(json!({"tool_response": {"exit_code": 2}})))
        .unwrap();
    assert_eq!(
        (run.command.as_str(), run.exit_code),
        ("dotnet build", Some(2))
    );
    assert_eq!(c.command(&bash(json!({}))).unwrap().exit_code, Some(0)); // PostToolUse runs only when the command succeeded
    let failed = json!({"hook_event_name": "PostToolUseFailure", "tool_name": "Bash", "tool_input": {"command": "x"}, "error": "Exit code 1\nboom"});
    assert_eq!(c.command(&failed).unwrap().exit_code, Some(1));
    assert_eq!(c.error_text(&failed).as_deref(), Some("Exit code 1\nboom"));
    assert_eq!(c.command(&json!({"hook_event_name": "PostToolUseFailure", "tool_name": "Bash", "tool_input": {"command": "x"}, "is_interrupt": true})).unwrap().exit_code, None);
    assert_eq!(
        c.search(&bash(
            json!({"tool_input": {"command": "grep -rn PrescriptionService src"}})
        ))
        .as_deref(),
        Some("PrescriptionService")
    );
    assert_eq!(c.search(&json!({"hook_event_name": "PostToolUse", "tool_name": "Glob", "tool_input": {"pattern": "**/*Prescription*.cs"}})).as_deref(), Some("Prescription"));
}

#[test]
fn claude_code_edit_range_comes_from_the_structured_patch() {
    let input = json!({"tool_name": "Edit", "tool_input": {"file_path": "/r/a.cs"}, "tool_response": {"structuredPatch": [{"newStart": 10, "lines": [" a", "+b", "+c", " d", "-e"]}]}});
    let t = claude().tool(&input).unwrap();
    assert_eq!((t.line, t.end_line), (Some(11), Some(14))); // " a" is 10, "+b" 11, "+c" 12, " d" 13, and "-e" sits at 14, the line that took its place
}

#[test]
fn codex_reads_apply_patch_files_and_antigravity_its_own_shapes() {
    let codex = adapter("codex").unwrap();
    let patch =
        "*** Begin Patch\n*** Update File: src/a.cs\n@@\n*** Add File: src/b.cs\n*** End Patch";
    let input = json!({"hook_event_name": "PostToolUse", "tool_name": "apply_patch", "tool_input": {"command": patch}});
    assert_eq!(codex.event_of(&input), Some(CanonicalEvent::Tool));
    let paths: Vec<String> = codex.tools(&input).into_iter().map(|t| t.path).collect();
    assert_eq!(paths, ["src/a.cs", "src/b.cs"]);
    let agy = adapter("antigravity").unwrap();
    assert_eq!(
        agy.event_of(&json!({"hookEventName": "PreInvocation", "invocationNum": 0})),
        Some(CanonicalEvent::Prompt)
    );
    assert_eq!(
        agy.event_of(&json!({"hookEventName": "PreInvocation", "invocationNum": 1})),
        None
    );
    assert_eq!(agy.session_id(&json!({"conversationId": "c1"})), "c1");
    assert!(!agy.tool_context());
    let ctx: Value = serde_json::from_str(&agy.context(CanonicalEvent::Prompt, "b", None)).unwrap();
    assert_eq!(
        ctx,
        json!({"injectSteps": [{"systemMessage": {"systemMessage": "b"}}]})
    );
}
