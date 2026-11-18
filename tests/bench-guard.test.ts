import { describe, expect, test } from "bun:test";
import { decideBash } from "../bench/guard-git";

const guardPath = new URL("../bench/guard-git.ts", import.meta.url).pathname;

async function runGuard(command: string) {
  const proc = Bun.spawn(["bun", guardPath], { stdin: "pipe", stdout: "pipe", stderr: "pipe" });
  proc.stdin.write(JSON.stringify({ hook_event_name: "PreToolUse", tool_name: "Bash", tool_input: { command } }));
  proc.stdin.end();
  const stdout = await new Response(proc.stdout).text();
  return { stdout, code: await proc.exited };
}

describe("bench git guard", () => {
  test("allows git log", () => {
    expect(decideBash("git log --oneline -5")).toEqual({ allow: true });
    expect(decideBash("git status && git diff HEAD~1 | head")).toEqual({ allow: true });
  });

  test("allows git -C <path> log and git --no-pager -c k=v show", () => {
    expect(decideBash("git -C /tmp/some/repo log")).toEqual({ allow: true });
    expect(decideBash("git --no-pager -c k=v show HEAD")).toEqual({ allow: true });
  });

  test("denies git -C <path> push", () => {
    const d = decideBash("git -C /tmp/some/repo push origin main");
    expect(d.allow).toBe(false);
  });

  test("denies a write hidden after && ; | or inside $( )", () => {
    for (const cmd of [
      "git log && git commit -m x",
      "git status; git reset --hard",
      "git log | git apply",
      "echo $(git checkout main)",
      "echo `git push`",
      'echo "$(git push)"',
      "bash -c 'git push'",
      "FOO=1 git push",
    ]) {
      expect(decideBash(cmd).allow).toBe(false);
    }
  });

  test("denies git branch -D but allows listing", () => {
    expect(decideBash("git branch -D feature").allow).toBe(false);
    expect(decideBash("git branch newbranch").allow).toBe(false);
    expect(decideBash("git branch").allow).toBe(true);
    expect(decideBash("git branch -a --list").allow).toBe(true);
  });

  test("leaves a command without git alone", () => {
    expect(decideBash("ls -la && grep git README.md")).toEqual({ allow: true });
  });

  test("the script prints a deny decision for a write and nothing for a read", async () => {
    const write = await runGuard("git push");
    expect(write.code).toBe(0);
    const out = JSON.parse(write.stdout);
    expect(out.hookSpecificOutput.hookEventName).toBe("PreToolUse");
    expect(out.hookSpecificOutput.permissionDecision).toBe("deny");
    expect(typeof out.hookSpecificOutput.permissionDecisionReason).toBe("string");
    const read = await runGuard("git log");
    expect(read.code).toBe(0);
    expect(read.stdout).toBe("");
  });
});

describe("bench git guard quoting", () => {
  test("a write after a closed command substitution inside quotes is still seen", () => {
    expect(decideBash('echo "`ls`"; git push').allow).toBe(false);
    expect(decideBash('echo "$(ls)"; git push').allow).toBe(false);
    expect(decideBash('echo "$(git log)" "x"').allow).toBe(true);
  });
});
