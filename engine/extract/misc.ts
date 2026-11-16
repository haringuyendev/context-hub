import type { CtxhubConfig } from "../config.ts";
import { extractFeatureCodes } from "../features.ts";
import type { Report, TestFile } from "../types.ts";

const TEST_DIR = /(^|\/)HIS\.Tests\/([^/]+)\//;

/** `REPORT/R04R90001.repx` -> code `R04R90001`. */
export function extractReport(file: string): Report {
  return { code: file.split("/").pop()!.replace(/\.[^.]*$/, ""), file };
}

export function extractTest(file: string, cfg: CtxhubConfig): TestFile {
  const feature = extractFeatureCodes(file, cfg)[0];
  return { file, module: TEST_DIR.exec(file)?.[2] ?? "", ...(feature ? { feature } : {}) };
}
