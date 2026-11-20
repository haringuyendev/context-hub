/**
 * The cap every read tool's reply must fit in, and the paging that keeps it there. A reply that
 * fits is the plain list or object it always was; one that does not becomes `{ items, more }` (or
 * the object plus a `more` key), where `more` is the exact call to make for the next page.
 */
import { createHmac, randomBytes } from "node:crypto";
import { HttpError } from "./auth.ts";
import { noteSource } from "./usage.ts";

export const MAX_REPLY_BYTES = 4096;

/** Room kept for list items when the base of an object page is too big: the base is cut to leave this much. */
const MIN_ITEM_ROOM = 1024;

export type More = { tool: string; args: Record<string, unknown> };
/** `key` binds the cursor when several calls share one `tool` (the `hub` modes); it defaults to `tool`. */
type Call = { tool: string; args: Record<string, unknown>; key?: string };

const SECRET = randomBytes(32);
const bytes = (v: unknown): number => Buffer.byteLength(JSON.stringify(v));
const invalidCursor = () => new HttpError(422, "invalid_field:cursor");

function mac(tool: string, start: number): string {
  return createHmac("sha256", SECRET).update(`${tool}\n${start}`).digest("base64url").slice(0, 16);
}

/** An opaque position in `tool`'s result: bound to the tool and tamper-evident (valid for this process only). */
export function encodeCursor(tool: string, start: number): string {
  return Buffer.from(JSON.stringify({ t: tool, s: start, h: mac(tool, start) })).toString("base64url");
}

/** The start offset a cursor stands for; `undefined` is the first page. */
export function decodeCursor(tool: string, cursor: string | undefined): number {
  if (cursor === undefined) return 0;
  try {
    const c = JSON.parse(Buffer.from(cursor, "base64url").toString("utf8"));
    if (c && c.t === tool && Number.isInteger(c.s) && c.s >= 0 && typeof c.h === "string" && c.h === mac(tool, c.s)) return c.s;
  } catch {
    // falls through to the refusal
  }
  throw invalidCursor();
}

/** `text` cut to at most `maxBytes` of UTF-8, on a character (code point) boundary. */
export function cutText(text: string, maxBytes: number): string {
  let used = 0;
  let out = "";
  for (const ch of text) {
    const n = Buffer.byteLength(ch);
    if (used + n > maxBytes) break;
    used += n;
    out += ch;
  }
  return out;
}

type Leaf = { holder: Record<string, unknown>; key: string };

function leaves(value: unknown, out: Leaf[] = []): Leaf[] {
  if (value && typeof value === "object") {
    const holder = value as Record<string, unknown>;
    for (const key of Object.keys(holder)) {
      if (typeof holder[key] === "string") out.push({ holder, key });
      else leaves(holder[key], out);
    }
  }
  return out;
}

/** A copy of `item` whose longest text fields are cut until it is at most `budget` bytes; `cut` says whether any was. */
export function shrink<T>(item: T, budget: number): { item: T; cut: boolean } {
  const copy = structuredClone(item);
  const all = leaves({ v: copy });
  let cut = false;
  for (;;) {
    const size = bytes(copy);
    if (size <= budget) break;
    let longest: Leaf | undefined;
    let longestBytes = 0;
    for (const l of all) {
      const n = Buffer.byteLength(l.holder[l.key] as string);
      if (n > longestBytes) [longest, longestBytes] = [l, n];
    }
    if (!longest || longestBytes === 0) break;
    longest.holder[longest.key] = cutText(longest.holder[longest.key] as string, Math.max(0, longestBytes - (size - budget)));
    cut = true;
  }
  return { item: (copy as unknown) as T, cut };
}

function moreFor(call: Call, next: number): More {
  return { tool: call.tool, args: { ...call.args, cursor: encodeCursor(call.key ?? call.tool, next) } };
}

/**
 * How many of `sizes` (in order) fit in `room` bytes, each costing its size plus a comma. At least one
 * item is always taken, so a page never stalls; `alone` says that one did not fit by itself.
 */
function take(sizes: number[], room: number): { count: number; alone: boolean } {
  let used = 0;
  let count = 0;
  while (count < sizes.length && used + sizes[count] + (count ? 1 : 0) <= room) {
    used += sizes[count] + (count ? 1 : 0);
    count++;
  }
  return count === 0 ? { count: 1, alone: true } : { count, alone: false };
}

/** `items` from `start` on, as the plain list if all of it fits, else one page `{ items, more }`. */
export function pageItems<T>(
  items: T[], call: Call, start = 0, cap = MAX_REPLY_BYTES,
): T[] | { items: T[]; more?: More; truncated?: true } {
  const rest = items.slice(start);
  const fullBytes = bytes(items);
  // The full size is credited as the source on the first page only; later pages count 0 source, so reading them all nets out.
  const credit = start === 0 ? fullBytes : 0;
  if (start === 0 && fullBytes <= cap) return noteSource(rest, fullBytes);
  if (rest.length === 0 || bytes({ items: rest }) <= cap) return noteSource({ items: rest }, credit);

  // Room for the envelope, reserving the widest `more` this page could carry.
  const envelope = bytes({ items: [], more: moreFor(call, items.length), truncated: true });
  const room = cap - envelope;
  const { count, alone } = take(rest.map(bytes), room);
  const next = start + count;
  const more = next < items.length ? moreFor(call, next) : undefined;
  if (alone) {
    const { item, cut } = shrink(rest[0], room);
    return noteSource({ items: [item], ...(more ? { more } : {}), ...(cut ? { truncated: true as const } : {}) }, credit);
  }
  return noteSource({ items: rest.slice(0, count), ...(more ? { more } : {}) }, credit);
}

/**
 * An object whose `lists` (key -> its full array) are paged as one run, in key order, from `start`.
 * It is returned as is if it fits; otherwise each list holds only its share of the page and `more`
 * says how to fetch the next one. Lists wholly before `start` come back empty.
 */
export function pageObject<T extends object>(
  base: T, lists: Record<string, unknown[]>, call: Call, start = 0, cap = MAX_REPLY_BYTES,
): T & { more?: More } {
  const full = { ...base, ...lists } as T & Record<string, unknown[]>;
  const fullBytes = bytes(full);
  if (start === 0 && fullBytes <= cap) return noteSource(full, fullBytes);

  const keys = Object.keys(lists);
  const flat = keys.flatMap((key) => lists[key].map((item) => ({ key, item })));
  const shellOf = (b: T) => (extra: object) => ({ ...b, ...Object.fromEntries(keys.map((k) => [k, []])), ...extra });
  // A base that alone leaves no room for a list item has its text cut first, so a page never passes the cap.
  const reserve = bytes(shellOf(base)({ more: moreFor(call, flat.length), truncated: true }));
  const fitted = reserve > cap - MIN_ITEM_ROOM ? shrink(base, Math.max(0, cap - MIN_ITEM_ROOM - (reserve - bytes(base)))) : undefined;
  const shell = shellOf(fitted ? fitted.item : base);
  const room = cap - bytes(shell({ more: moreFor(call, flat.length), truncated: true }));
  const rest = flat.slice(start);
  const { count, alone } = take(rest.map((e) => bytes(e.item)), room);
  const taken = rest.slice(0, count);
  const next = start + taken.length;

  let truncated = fitted?.cut ?? false;
  const page = Object.fromEntries(keys.map((k) => [k, [] as unknown[]]));
  for (const { key, item } of taken) {
    if (alone) {
      const s = shrink(item, room);
      truncated = truncated || s.cut;
      page[key].push(s.item);
    } else page[key].push(item);
  }
  return noteSource(shell({
    ...page,
    ...(next < flat.length ? { more: moreFor(call, next) } : {}),
    ...(truncated ? { truncated: true } : {}),
  }) as T & { more?: More }, start === 0 ? fullBytes : 0);
}
