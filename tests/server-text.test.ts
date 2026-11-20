import { describe, expect, test } from "bun:test";
import { foldText, ftsTerms, splitIdentifier } from "../src/text";

describe("splitIdentifier", () => {
  test("AddPrescription splits at the capital", () => {
    expect(splitIdentifier("AddPrescription")).toEqual(["add", "prescription"]);
  });
  test("a feature code stays whole before the suffix", () => {
    expect(splitIdentifier("M02F00720Controller")).toEqual(["m02f00720", "controller"]);
  });
  test("an acronym stays whole before the next word", () => {
    expect(splitIdentifier("CUPrescription")).toEqual(["cu", "prescription"]);
  });
  test("underscores and hyphens separate words", () => {
    expect(splitIdentifier("get_all-orders")).toEqual(["get", "all", "orders"]);
  });
});

describe("foldText and ftsTerms", () => {
  test("text with and without Vietnamese diacritics folds to the same string, đ included", () => {
    expect(foldText("Chỉ định thuốc, Đơn")).toBe("chi dinh thuoc, don");
    expect(foldText("Chỉ định thuốc, Đơn")).toBe(foldText("chi dinh thuoc, don"));
  });
  test("a query of punctuation only gives null", () => {
    expect(ftsTerms(' "*:()[] -- ')).toBeNull();
    expect(ftsTerms("")).toBeNull();
  });
  test("each word is folded, quoted and joined by OR", () => {
    expect(ftsTerms("Chỉ định")).toBe('"chi" OR "dinh"');
  });
});
