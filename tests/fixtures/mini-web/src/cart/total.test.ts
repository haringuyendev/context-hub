import { expect, test } from "bun:test";
import { cartTotal } from "./total";

test("cartTotal sums price times qty", () => {
  expect(cartTotal([{ price: 2, qty: 3 }])).toBe(6);
});
