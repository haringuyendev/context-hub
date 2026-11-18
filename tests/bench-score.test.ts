import { describe, expect, test } from "bun:test";
import { scoreAnswer } from "../bench/score";

describe("scoreAnswer", () => {
  test("scores the share of expected items present", () => {
    const r = scoreAnswer("Gọi PrescriptionController và OrderService", ["PrescriptionController", "OrderService", "BillingRepo"]);
    expect(r).toEqual({ score: 2 / 3, found: ["PrescriptionController", "OrderService"], missing: ["BillingRepo"] });
  });

  test("matches without regard to case or Vietnamese diacritics", () => {
    const r = scoreAnswer("Màn hình KÊ ĐƠN thuốc", ["ke don", "Đơn Thuốc"]);
    expect(r).toEqual({ score: 1, found: ["ke don", "Đơn Thuốc"], missing: [] });
  });

  test("a question without an answer key is not scored", () => {
    expect(scoreAnswer("anything", undefined)).toEqual({ score: null });
    expect(scoreAnswer("anything", [])).toEqual({ score: null });
  });
});
