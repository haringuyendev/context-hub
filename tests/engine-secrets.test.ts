import { describe, expect, test } from "bun:test";
import { redactLines, scanSecrets } from "../engine/secrets.ts";

// Samples are assembled at runtime so this file itself never looks like a secret.
const AWS = "AKIA" + "ABCDEFGHIJKLMNOP";
const PEM = "-----BEGIN RSA " + "PRIVATE KEY-----";
const BEARER = "Bearer " + "abcdefghijklmnopqrstuvwxyz0123";

const cases: [string, string, string][] = [
  ["aws_key", `var k = "${AWS}";`, `var k = "${AWS}"; // example`],
  ["private_key", PEM, `${PEM} placeholder`],
  ["password_assign", `password = "supersecret123"`, `password = "supersecret123" // example`],
  ["connection_string", `Server=db;Database=his;User Id=sa;Password=Hunter22;`, `Server=xxx;Database=his;Password=Hunter22;`],
  ["bearer", `Authorization: ${BEARER}`, `Authorization: ${BEARER} example`],
];

describe("scanSecrets", () => {
  for (const [rule, hit, ignored] of cases) {
    test(`${rule}: matches, and is skipped on an example line`, () => {
      expect(scanSecrets(`ok\n${hit}\n`).filter((h) => h.rule === rule)).toEqual([{ line: 2, rule }]);
      expect(scanSecrets(ignored)).toEqual([]);
    });
  }

  test("password_assign is case-insensitive and needs 8+ characters", () => {
    expect(scanSecrets(`API_KEY: 'abcdefgh12'`)).toEqual([{ line: 1, rule: "password_assign" }]);
    expect(scanSecrets(`Pwd=short`)).toEqual([]);
  });

  test("redactLines replaces each hit line with the marker and keeps the line count", () => {
    const text = `{\r\n  ok();\r\n  var pwd = "supersecret123";\r\n}`;
    const out = redactLines(text, (rule) => `/* [ctxhub: redacted ${rule}] */`);
    expect(out.hits).toEqual([{ line: 3, rule: "password_assign" }]);
    expect(out.text).toBe(`{\r\n  ok();\r\n/* [ctxhub: redacted password_assign] */\r\n}`);
    expect(scanSecrets(out.text)).toEqual([]);
    expect(redactLines("clean", () => "x")).toEqual({ text: "clean", hits: [] });
  });

  test("clean text has no hits", () => {
    expect(scanSecrets("var id = await _service.Save(request);\nreturn Ok(id);")).toEqual([]);
  });
});
