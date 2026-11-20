import { beforeAll, afterAll, expect, test } from "bun:test";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { decidePre, FIND_TOOL, RUN_TOOL, READ_BLOCK_BYTES } from "../plugin/core/sandbox-policy";

let cwd = "";
let bigLog = "", smallFile = "", bigTs = "", bigPng = "", bigBinary = "";

const realHome = process.env.HOME;
beforeAll(() => {
  cwd = mkdtempSync(join(tmpdir(), "ctxhub-policy-"));
  process.env.HOME = join(cwd, "home"); // never the real ~/.claude/settings.json
  const text = "line of log text\n".repeat(1200);
  bigLog = join(cwd, "big.log"); writeFileSync(bigLog, text);
  smallFile = join(cwd, "small.txt"); writeFileSync(smallFile, "tiny\n");
  bigTs = join(cwd, "big.ts"); writeFileSync(bigTs, text);
  bigPng = join(cwd, "big.png"); writeFileSync(bigPng, text);
  bigBinary = join(cwd, "big.dat"); writeFileSync(bigBinary, Buffer.concat([Buffer.from("ab\0cd"), Buffer.alloc(20000, 65)]));
});
afterAll(() => rmSync(cwd, { recursive: true, force: true }));

test("constants", () => {
  expect(READ_BLOCK_BYTES).toBe(16_384);
  expect(RUN_TOOL).toBe("mcp__plugin_medviet-context-hub_context-hub__hub_run");
  expect(FIND_TOOL).toBe("mcp__plugin_medviet-context-hub_context-hub__hub_find_output");
});

test("fixtures exceed the threshold", () => {
  expect(Bun.file(bigLog).size).toBeGreaterThan(16_384);
  expect(Bun.file(smallFile).size).toBeLessThan(16_384);
});

test("blocked kinds", () => {
  const blocked: [string, any, string][] = [
    ["Bash", { command: "bun test" }, "build"], ["Bash", { command: "cd x && npm run build" }, "build"],
    ["Bash", { command: "curl -s https://a.b" }, "http"], ["Bash", { command: "bun -e 'await fetch(\"http://x\")'" }, "http"],
    ["WebFetch", { url: "https://a.b" }, "fetch"], ["Read", { file_path: bigLog }, "read"],
    ["Bash", { command: `cat ${bigLog}` }, "dump"], ["Bash", { command: `tail ${bigLog}` }, "dump"],
    ["Bash", { command: "cat big.log" }, "dump"], ["Read", { file_path: "big.log" }, "read"],
  ];
  for (const [t, i, k] of blocked) expect([t, i, decidePre(t, i, cwd)?.kind]).toEqual([t, i, k]);
});

test("allowed runs", () => {
  const allowed: [string, any][] = [
    ["Bash", { command: "bun test 2>&1 | tail -20" }], ["Bash", { command: `cat ${bigLog} | grep ERR` }],
    ["Bash", { command: `head -n 50 ${bigLog}` }], ["Bash", { command: "CTXHUB_RAW=1 bun test" }],
    ["Bash", { command: `cat ${smallFile}` }], ["Bash", { command: "echo 'bun test'" }], ["Bash", { command: "git status" }],
    ["Read", { file_path: bigLog, offset: 1, limit: 50 }], ["Read", { file_path: bigTs }], ["Read", { file_path: bigPng }],
    ["Read", { file_path: bigBinary }], ["Read", { file_path: "/nope" }], ["Bash", { command: "cat <<EOF\nbun test\nEOF" }],
    ["Bash", { command: "bun test > out.txt" }], ["Bash", { command: "echo 'unclosed && bun test" }], ["Edit", {}],
  ];
  for (const [t, i] of allowed) expect([t, i, decidePre(t, i, cwd)]).toEqual([t, i, null]);
});

test("reason names the full hub_run call and the raw prefix", () => {
  const r = decidePre("Bash", { command: "bun test" }, cwd)!;
  expect(r.reason).toContain(`${RUN_TOOL}({"command":"bun test"`);
  expect(r.reason).toContain("CTXHUB_RAW=1");
  expect(Buffer.byteLength(r.reason)).toBeLessThanOrEqual(600);
});

test("fetch replacement is a valid shell string that cannot be broken by quotes", () => {
  const url = `https://a.b/x"');rm -rf /;('`;
  const r = decidePre("WebFetch", { url }, cwd)!;
  const args = JSON.parse(r.reason.slice(r.reason.indexOf(RUN_TOOL) + RUN_TOOL.length + 1).split("\n")[0].replace(/\)$/, ""));
  // run the command with bun replaced by a printer to prove the snippet arrives as one argv element
  const probe = Bun.spawnSync(["sh", "-c", args.command.replace(/^bun -e/, "printf %s")]);
  expect(probe.stdout.toString()).toBe(`console.log(await (await fetch(${JSON.stringify(url)})).text())`);
});

test("read reason carries path", () => {
  const r = decidePre("Read", { file_path: bigLog }, cwd)!;
  expect(r.reason).toContain(`${RUN_TOOL}({"path":${JSON.stringify(bigLog)}`);
});

test("fix round 1: replacement carries the whole original command", () => {
  const r = decidePre("Bash", { command: "cd x && npm run build" }, cwd)!;
  expect(r.reason).toContain(`"command":"cd x && npm run build"`);
});

test("fix round 1: informational flags let build tools run", () => {
  for (const command of ["tsc --version", "bun test --help", "mvn -v", "gradle --version"]) expect([command, decidePre("Bash", { command }, cwd)]).toEqual([command, null]);
  expect(decidePre("Bash", { command: "bun test" }, cwd)?.kind).toBe("build");
});

test("reason carries the hook's cwd in the replacement call and stays within 600 bytes", () => {
  for (const [tool, input] of [["Bash", { command: "bun test" }], ["WebFetch", { url: "https://a.b/c" }]] as const) {
    const r = decidePre(tool, input, cwd)!;
    expect(r.reason).toContain(`"cwd":${JSON.stringify(cwd)}`);
    expect(Buffer.byteLength(r.reason)).toBeLessThanOrEqual(600);
  }
});
