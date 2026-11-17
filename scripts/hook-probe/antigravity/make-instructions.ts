// Writes instruction files and skills at every location the shipped docs mention, each with a unique marker,
// into a temp dir (refuses anything under the real home):  bun make-instructions.ts <temp-dir>
//   global : home/.gemini/GEMINI.md, home/.gemini/config/rules/g-rule.md, home/.gemini/config/skills/g-skill/SKILL.md
//   project: repo/GEMINI.md, repo/.agents/rules/p-rule.md, repo/.agents/skills/p-skill/SKILL.md
// (repo/AGENTS.md is written by make-fixture.ts). After a run, check-instructions.ts reads the system prompt that the
// fake model received and reports which markers (and at which path) reached it.
import { mkdirSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { join, resolve } from "node:path";

const dir = resolve(process.argv[2] ?? "");
if (!process.argv[2] || dir === homedir() || (dir + "/").startsWith(homedir() + "/")) {
  console.error("refusing: pass a temporary directory outside the real home");
  process.exit(2);
}
const w = (p: string, s: string) => {
  mkdirSync(join(p, ".."), { recursive: true });
  writeFileSync(p, s);
};
const skill = (name: string, marker: string) => `---\nname: ${name}\ndescription: ${marker} throwaway skill.\n---\n\n${marker}-BODY\n`;
w(join(dir, "home/.gemini/GEMINI.md"), "MARK-GLOBAL-GEMINI-MD\n");
w(join(dir, "home/.gemini/config/rules/g-rule.md"), "MARK-GLOBAL-RULE\n");
w(join(dir, "home/.gemini/config/skills/g-skill/SKILL.md"), skill("g-skill", "MARK-GLOBAL-SKILL"));
w(join(dir, "repo/GEMINI.md"), "MARK-REPO-GEMINI-MD\n");
w(join(dir, "repo/.agents/rules/p-rule.md"), "MARK-REPO-RULE\n");
w(join(dir, "repo/.agents/skills/p-skill/SKILL.md"), skill("p-skill", "MARK-REPO-SKILL"));
console.log("written");
