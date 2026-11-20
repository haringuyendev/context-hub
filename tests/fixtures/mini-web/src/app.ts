import { cartTotal } from "./cart/total";

export function main(): number {
  return cartTotal([{ price: 10, qty: 2 }]);
}
