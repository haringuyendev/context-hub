import { x } from "./dep";

export class Greeter {}

export function helper(): number {
  return 1;
}

export function run(): number {
  return helper();
}
