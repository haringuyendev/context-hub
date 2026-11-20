// Throwaway probe (Task 1 of hub-sandbox). PROBE_MODE=deny|replace.
const event = process.argv[2];
const input = JSON.parse((await Bun.stdin.text()) || "{}");
const mode = process.env.PROBE_MODE;
if (mode === "deny" && event === "PreToolUse" && String(input.tool_input?.command ?? "").includes("probe-target")) {
  console.log(JSON.stringify({ hookSpecificOutput: { hookEventName: "PreToolUse", permissionDecision: "deny", permissionDecisionReason: "PROBE-DENY-7391" } }));
} else if (mode === "replace" && event === "PostToolUse") {
  console.log(JSON.stringify({ hookSpecificOutput: { hookEventName: "PostToolUse", updatedMCPToolOutput: "PROBE-REPLACE-7391" } }));
}
