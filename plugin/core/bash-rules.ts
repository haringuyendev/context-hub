// Claude Code's own Bash permission rules (deny/ask), read from settings so the sandbox never routes a rule-bound command around them.
import { readFileSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";
import { realPath, rootOfDir } from "./repo.ts";

export type BashRule = "deny" | "ask";

function rulesIn(file: string, kind: BashRule): string[] {
  try {
    const list = JSON.parse(readFileSync(file, "utf8"))?.permissions?.[kind];
    return Array.isArray(list) ? list.filter((r): r is string => typeof r === "string") : [];
  } catch { return []; }
}

/** The pattern inside `Bash(...)`; "" for a bare `Bash` (every command); null when the rule is for another tool. */
function patternOf(rule: string): string | null {
  const r = rule.trim();
  if (r === "Bash") return "";
  const m = /^Bash\((.*)\)$/s.exec(r);
  return m && m[1].trim() !== "" ? m[1].trim() : null;
}

function matches(pattern: string, text: string): boolean {
  if (pattern === "") return true;
  if (pattern.endsWith(":*")) {
    const prefix = pattern.slice(0, -2);
    return text === prefix || text.startsWith(prefix + " ");
  }
  if (!pattern.includes("*")) return text === pattern;
  const re = pattern.split("*").map((p) => p.replace(/[.+?^${}()|[\]\\]/g, "\\$&")).join(".*");
  return new RegExp(`^${re}$`, "s").test(text);
}

const normalise = (s: string): string => s.trim().replace(/\s+/g, " ").replace(/^(["'])([^"']*)\1/, "$2");

/**
 * "deny" or "ask" when a Bash rule in the user's or the repo's settings covers the command or one of its && || ; | & segments (deny wins); else null.
 * Project rules come from `projectDir` (the bridge's start directory) when given, otherwise from the repo around `cwd`.
 */
export function bashRuleFor(command: string, cwd: string, home: string = homedir(), projectDir?: string): BashRule | null {
  const files = [join(home, ".claude", "settings.json")];
  const roots = projectDir ? [...new Set([realPath(projectDir), rootOfDir(projectDir)].filter((r): r is string => !!r))] : [rootOfDir(cwd)].filter((r): r is string => !!r);
  for (const root of roots) files.push(join(root, ".claude", "settings.json"), join(root, ".claude", "settings.local.json"));
  const candidates = [command, ...command.split(/&&|\|\||\|&|;|\||&|\n/)].map(normalise).filter(Boolean);
  for (const kind of ["deny", "ask"] as const) {
    for (const file of files) {
      for (const rule of rulesIn(file, kind)) {
        const pattern = patternOf(rule);
        if (pattern !== null && candidates.some((c) => matches(pattern, c))) return kind;
      }
    }
  }
  return null;
}
