import { describe, expect, test } from "bun:test";
import { GUARD_MARKER, decideBash } from "../bench/guard-git";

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

  test("allows git -C <path> log and git --no-pager -c color.ui=false show", () => {
    expect(decideBash("git -C /tmp/some/repo log")).toEqual({ allow: true });
    expect(decideBash("git --no-pager -c color.ui=false show HEAD")).toEqual({ allow: true });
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
    expect(decideBash("ls -la && grep -rn TODO src")).toEqual({ allow: true });
  });

  test("the script prints a deny decision for a write and nothing for a read", async () => {
    const write = await runGuard("git push");
    expect(write.code).toBe(0);
    const out = JSON.parse(write.stdout);
    expect(out.hookSpecificOutput.hookEventName).toBe("PreToolUse");
    expect(out.hookSpecificOutput.permissionDecision).toBe("deny");
    expect(out.hookSpecificOutput.permissionDecisionReason.startsWith("[bench-guard]")).toBe(true);
    expect(GUARD_MARKER).toBe("[bench-guard]");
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

describe("bench git guard fail-closed", () => {
  const denied = (cmds: string[]) => {
    for (const cmd of cmds) expect([cmd, decideBash(cmd).allow]).toEqual([cmd, false]);
  };

  test("shell keywords and braces do not hide a write", () => {
    denied(["if true; then git push; fi", "{ git push; }", "! git push", "for i in 1; do git push; done"]);
  });

  test("wrappers with value options and find -exec do not hide a write", () => {
    denied(["env -u X git push", "sudo -u root git push", "nice -n 10 git push", "xargs -I {} git push", "find . -exec git push \;", "env sh -c 'echo $(git push)'"]);
  });

  test("bare git, git with a substitution, or a computed command name is refused", () => {
    denied(["git $(echo push) origin", "git", "git -C /tmp", "$G push", "g?t push"]);
  });

  test("allowed subcommands cannot be made to run programs", () => {
    denied([
      "git -c core.fsmonitor='touch /tmp/x' status",
      "git -c core.pager='touch x' log",
      "git -c core.sshCommand=x log",
      "git grep -O'touch x' foo",
      "git grep --open-files-in-pager=x foo",
      "git grep -nOless foo",
      "git diff --ext-diff",
      "git show --textconv HEAD",
      "git --exec-path=/x log",
      "git log --output=/tmp/x",
      "git log --outp=/tmp/x",
      "git diff --o=/tmp/x",
    ]);
  });

  test("whitelisted config keys and value-taking branch flags still work", () => {
    expect(decideBash("git -c core.quotepath=false log").allow).toBe(true);
    expect(decideBash("git branch --contains abc123").allow).toBe(true);
    expect(decideBash("git branch --merged main --sort committerdate").allow).toBe(true);
  });

  test("the script fails closed on malformed hook input", async () => {
    const proc = Bun.spawn(["bun", guardPath], { stdin: "pipe", stdout: "pipe", stderr: "pipe" });
    proc.stdin.write("not json");
    proc.stdin.end();
    const out = JSON.parse(await new Response(proc.stdout).text());
    expect(out.hookSpecificOutput.permissionDecision).toBe("deny");
  });
});

describe("bench git guard round 2", () => {
  const denied = (cmds: string[]) => {
    for (const cmd of cmds) expect([cmd, decideBash(cmd).allow]).toEqual([cmd, false]);
  };

  test("an env-var prefix before git is refused", () => {
    denied([
      "GIT_EXTERNAL_DIFF='git push' git diff",
      "GIT_PAGER='git push' git log",
      "GIT_SSH_COMMAND='git push' git log",
      "GIT_CONFIG_COUNT=1 GIT_CONFIG_KEY_0=core.pager GIT_CONFIG_VALUE_0='git push' git log",
      "FOO=1 git log",
    ]);
  });

  test("a substitution inside a git command line is refused", () => {
    denied([
      "git log $(echo --output=/tmp/x)",
      "git log `echo --output=/tmp/x`",
      'git log "$(echo --output=/tmp/x)"',
      "git diff <(echo x)",
      "git log $(echo a) b",
    ]);
  });

  test("an option-looking word after -- stays allowed", () => {
    expect(decideBash("git log -- --output=x").allow).toBe(true);
    expect(decideBash("git log && echo $(date)").allow).toBe(true);
  });

  test("refuses rg --pre and --pre-glob, spaced or joined with =", () => {
    for (const c of ["rg --pre ./evil.sh foo", "rg --pre=./evil.sh foo", "rg -n --pre-glob '*.gz' --pre x foo", "rg --pre-glob=*.gz foo", "ls | rg --pre x foo", "/usr/bin/rg --pre x foo", "echo hi; rg foo --pre sh"]) {
      const d = decideBash(c);
      expect(d.allow).toBe(false);
      if (!d.allow) expect(d.reason).toContain(GUARD_MARKER);
    }
  });

  test("refuses unquoted > and >> redirects in any segment", () => {
    for (const c of ["echo x > out.txt", "cat a >> b", "ls>out", "git log > log.txt", "rg foo | head >f", "ls && echo x 1>f", "cat a 2>err.txt", "echo x >/dev/null > f", "cat a >| f", "echo x &> f", "cat a >(tee f)", "echo $(echo x > f)", "echo \"$(echo x > f)\"", "cat a >/dev/nullx", "cat a >> /dev/null"]) {
      const d = decideBash(c);
      expect(d.allow).toBe(false);
      if (!d.allow) expect(d.reason).toContain(GUARD_MARKER);
    }
  });

  test("still allows rg, git log, and the harmless redirects", () => {
    for (const c of ["rg -n foo src", "git log --oneline", "cmd 2>&1 | head", "ls 2>/dev/null", "cat a >/dev/null", "cat a > /dev/null 2>&1", "rg 'a>b' src", "rg \"x > y\" src", "grep -n \"--pre\" README.md", "rg foo; ls 2>&1"]) {
      expect(decideBash(c)).toEqual({ allow: true });
    }
  });
});
