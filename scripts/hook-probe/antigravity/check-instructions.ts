// Reports which markers reached the model: bun check-instructions.ts <temp-dir>/llm/req-001.json
import { readFileSync } from "node:fs";
import { findMarkedTempRoot } from "./guard.ts";

if (!findMarkedTempRoot(process.argv[2])) {
  console.error("refusing: the path is not inside a marked temporary probe directory");
  process.exit(2);
}
const req = JSON.parse(readFileSync(process.argv[2] ?? "", "utf8"));
const body = JSON.parse(req.body);
const sys: string = (body.systemInstruction?.parts ?? []).map((p: { text?: string }) => p.text ?? "").join("\n");
const user: string = JSON.stringify(body.contents);
for (const m of ["MARK-GLOBAL-GEMINI-MD", "MARK-GLOBAL-RULE", "MARK-GLOBAL-SKILL", "MARK-GLOBAL-SKILL-BODY", "MARK-REPO-GEMINI-MD", "MARK-REPO-RULE", "MARK-REPO-SKILL", "MARK-REPO-SKILL-BODY", "PROBE-REPO-AGENTS-7391"]) {
  const i = sys.indexOf(m);
  const ctx = i < 0 ? "" : sys.slice(Math.max(0, sys.lastIndexOf("\n", i - 1) - 160), i + m.length).replace(/\s+/g, " ").slice(-200);
  console.log(`${m}: system=${i >= 0} contents=${user.includes(m)} ${ctx ? "…" + ctx : ""}`);
}
