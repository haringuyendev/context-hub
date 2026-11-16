import { test, expect } from "bun:test";
import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { loadConfig } from "../engine/config.ts";
import { walk } from "../engine/walk.ts";
import { extractFeatureCodes, featureOfPath, moduleOf } from "../engine/features.ts";

const FIXTURE = join(import.meta.dir, "fixtures", "mini-his");

test("loadConfig without a file returns defaults", () => {
  const dir = mkdtempSync(join(tmpdir(), "ctxhub-cfg-"));
  const cfg = loadConfig(dir);
  expect(cfg.conventions).toBe("his-server");
  expect(cfg.default_branch).toBe("main");
  expect(cfg.feature_regex).toBe("(?<![A-Za-z0-9])([A-Z][A-Z0-9]{1,2})F([0-9]{5})(?![0-9])");
  expect(cfg.exclude).toEqual([
    ".env*", "*.pem", "*.key", "appsettings.*.json", "Deploy/Data/**",
    "bin/**", "obj/**", ".gitnexus/**", ".git/**", "node_modules/**",
  ]);
  expect(cfg.server_url).toBeUndefined();
});

test("walk skips .env and returns both controllers, sorted posix paths", async () => {
  const files = await walk(FIXTURE, loadConfig(FIXTURE));
  expect(files).not.toContain(".env");
  expect(files).toContain("HIS.API/Controllers/M02/M02F00720Controller.cs");
  expect(files).toContain("HIS.API/Controllers/IAM/IAMF40030Controller.cs");
  expect(files).toContain("REPORT/R04R90001.repx");
  expect(files).toEqual([...files].sort());
});

test("walk honours ** and * excludes", async () => {
  const cfg = { ...loadConfig(FIXTURE), exclude: ["HIS.API/**", "*.sql"] };
  const files = await walk(FIXTURE, cfg);
  expect(files.some((f) => f.startsWith("HIS.API/"))).toBe(false);
  expect(files.some((f) => f.endsWith(".sql"))).toBe(false);
  expect(files).toContain("HIS.Server/Service/M02/M02F00720Service.cs");
});

test("extractFeatureCodes is case-sensitive, unique, ordered", () => {
  const cfg = loadConfig(FIXTURE);
  expect(extractFeatureCodes("fix(M02F30000): ... m02f00720", cfg)).toEqual(["M02F30000"]);
  expect(extractFeatureCodes("20260724_M02F40010_LaborChart.sql", cfg)).toEqual(["M02F40010"]);
  expect(extractFeatureCodes("IAMF40030 and DWHF00000", cfg)).toEqual(["IAMF40030", "DWHF00000"]);
  expect(extractFeatureCodes("M02F00720 IAMF40030 M02F00720", cfg)).toEqual(["M02F00720", "IAMF40030"]);
});

test("moduleOf and featureOfPath", () => {
  const cfg = loadConfig(FIXTURE);
  expect(moduleOf("M02F00720")).toBe("M02");
  expect(featureOfPath("HIS.API/Controllers/M02/M02F00720Controller.cs", cfg)).toEqual({ feature: "M02F00720", module: "M02" });
  expect(featureOfPath("HIS.Server/Service/M02/AdmissionWarningService.cs", cfg)).toEqual({ module: "M02" });
});
