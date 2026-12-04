//! Instructions sent in the MCP initialize response: shared product rules, followed by the caller's role.
use ctxhub_store::auth::Role;

pub const INSTRUCTIONS: &str = concat!(
    "For questions about code or prior work in an enrolled repository, call `hub` before searching manually. Use symbol mode for exact function or type names; find mode for paths; `fast_search` for concepts; feature mode for features; overview mode for impact.",
    "\n",
    "Pass the repo when known. Cite repo, file, line and commit. Use the cursor from `more` for pagination. Open a ref with get mode. Omit branch to use the default branch.",
    "\n",
    "If no result is found, say \"the hub has no information on this yet\"; do not guess.",
    "\n",
    "State the indexed commit and date (see hub_state).",
    "\n",
    "A feature is a group of related files; call hub_features for its name instead of guessing.",
    "\n",
    "For BA or PO users, end with a section titled \"Suggested tasks for developers\".",
    "\n",
    "A by-name resolution means \"possible\", not \"certain\".",
    "\n",
    "Reply in English. Use business language for BA/PO users; mention file and function names only in the sources section. Developers may see them directly.",
    "\n",
    "When entering a repo, call hub_state for in-progress notes and active knowledge.",
    "\n",
    "Before editing a file, use hub find mode with its path (or hub_file).",
    "\n",
    "At the end of a session with changes, call hub_note; for durable decisions, call hub_submit with kind \"knowledge\"."
);

/// Shared instructions plus the caller's role, so role-specific guidance can be applied.
pub fn instructions_for(role: Role) -> String {
    format!("{INSTRUCTIONS}\nThe current user's role is: {role}.")
}
