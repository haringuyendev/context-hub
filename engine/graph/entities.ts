import { extractEntities } from "../extract/entities.ts";
import { findAttr } from "../extract/util.ts";
import { DEFAULT_CONFIG } from "./entry-hisserver.ts";
import { typeFinder } from "./di.ts";
import { linesOf, type EntryCtx } from "./route-path.ts";
import type { GEdge, GEntity } from "./types.ts";

const DBSET = /\bDbSet\s*<\s*([\w.]+)\s*>/;
const PRISMA_MODEL = /^\s*model\s+(\w+)\s*\{/;
const IDENTIFIER = /[A-Za-z_]\w*/g;
/** Comments and string literals, which name things without using them. */
const NOISE = /\/\/[^\n]*|\/\*[\s\S]*?\*\/|@"(?:[^"]|"")*"|\$?"(?:[^"\\\n]|\\.)*"|'(?:[^'\\\n]|\\.)*'|`[^`]*`/g;
const CALLABLE = new Set(["method", "ctor", "function"]);

type Found = GEntity & { names: Set<string> };

/**
 * Data entities and the symbols that touch them. C#: a class held by a `DbSet<T>` or placed in the convention's
 * entity folder; TypeScript: a Prisma `model`, a class with `@Entity()`. A method, constructor or function whose
 * text mentions an entity's name or its DbSet's name gets a `uses_entity` edge to it; a name two entities share is
 * too ambiguous to tell and gives none.
 */
export function entityGraph(ctx: EntryCtx): { entities: GEntity[]; edges: GEdge[] } {
  const found = new Map<string, Found>();
  const add = (e: GEntity, ...names: string[]): void => {
    const known = found.get(e.id);
    if (known) names.forEach((n) => known.names.add(n));
    else found.set(e.id, { ...e, names: new Set([e.name, ...names]) });
  };

  const find = typeFinder(ctx);
  const cfg = ctx.cfg ?? DEFAULT_CONFIG;
  for (const [file, parsed] of ctx.parsed) {
    const byId = new Map(parsed.symbols.map((s) => [s.id, s]));
    if (file.endsWith(".cs")) {
      for (const e of extractEntities(file, parsed.symbols, cfg)) {
        const cls = byId.get(`${file}#${e.table}`);
        const table = (cls && findAttr(cls, /^Table$/)?.arg) || e.table;
        add({ id: `${file}#${e.table}`, name: e.table, table, file, line: e.loc.line });
      }
      for (const prop of parsed.symbols.filter((s) => s.kind === "property")) {
        const type = DBSET.exec(prop.signature)?.[1];
        const target = type && find(type, file);
        if (!target || target.kind !== "class") continue;
        const cls = ctx.parsed.get(target.file)?.symbols.find((s) => s.id === target.id);
        add({ id: target.id, name: target.name, table: (cls && findAttr(cls, /^Table$/)?.arg) || prop.name, file: target.file, line: target.line }, prop.name);
      }
    } else {
      for (const cls of parsed.symbols.filter((s) => s.kind === "class")) {
        const entity = findAttr(cls, /^Entity$/);
        if (entity) add({ id: cls.id, name: cls.name, table: entity.arg ?? cls.name, file, line: cls.loc.line });
      }
    }
  }
  for (const file of ctx.files ?? []) if (file.endsWith(".prisma")) for (const e of prismaModels(file, ctx.read(file))) add(e);

  const entities = [...found.values()].map(({ names: _names, ...e }) => e);
  return { entities, edges: usesEntity(ctx, [...found.values()]) };
}

function prismaModels(file: string, text: string): GEntity[] {
  const out: GEntity[] = [];
  const lines = text.split("\n");
  for (let i = 0; i < lines.length; i++) {
    const name = PRISMA_MODEL.exec(lines[i]!)?.[1];
    if (!name) continue;
    let table = name;
    for (let j = i + 1; j < lines.length && !lines[j]!.includes("}"); j++) table = /@@map\(\s*"([^"]*)"/.exec(lines[j]!)?.[1] ?? table;
    out.push({ id: `${file}#${name}`, name, table, file, line: i + 1 });
  }
  return out;
}

function usesEntity(ctx: EntryCtx, entities: Found[]): GEdge[] {
  const owners = new Map<string, Found[]>();
  for (const e of entities) for (const n of e.names) owners.set(n, [...(owners.get(n) ?? []), e]);
  const lines = linesOf(ctx.read);
  const edges: GEdge[] = [];
  for (const s of ctx.symbols) {
    if (!CALLABLE.has(s.kind)) continue;
    const text = lines(s.file).slice(s.line - 1, s.end_line).join("\n").replace(NOISE, " ");
    const hit = new Set<string>();
    for (const token of text.match(IDENTIFIER) ?? []) {
      const list = owners.get(token);
      if (list?.length !== 1) continue;
      const entity = list[0]!;
      if (hit.has(entity.id) || s.id === entity.id || s.id.startsWith(`${entity.id}.`)) continue;
      hit.add(entity.id);
      edges.push({ src: s.id, dst: entity.id, kind: "uses_entity", confidence: "low", reason: "name-unique-guess" });
    }
  }
  return edges;
}
