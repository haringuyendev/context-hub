import { listDocs, writeDoc } from "./store.ts";

/** Create the standard file set for a new project. Returns created paths. */
export async function scaffoldProject(slug: string, title: string, summary = ""): Promise<string[]> {
  if (!/^[a-z0-9][a-z0-9-]*$/.test(slug)) throw new Error("slug must be lowercase letters, digits and dashes");
  if ((await listDocs({ project: slug })).length) throw new Error(`project ${slug} already exists`);
  const today = new Date().toISOString().slice(0, 10);
  const created: string[] = [];

  created.push(
    (
      await writeDoc(
        `projects/${slug}/index.md`,
        `# ${title}

${summary || "_One paragraph: what this project is and why it exists._"}

## Goals

-

## Non-goals

-

## Key links

- Repo:
- Tracker:
- Docs:

## People

| Role | Who |
|------|-----|
| Owner | |
`,
        { title, status: "active", summary, owner: "", repo: "", stack: [], tags: [], created: today },
      )
    ).path,
  );

  created.push(
    (
      await writeDoc(
        `projects/${slug}/state.md`,
        `# Current state

_Updated whenever something materially changes. Keep it short: an agent reads this to know what is going on right now._

## Where we are

-

## In progress

| What | Who | Since | Notes |
|------|-----|-------|-------|

## Blockers / open questions

-

## Next up

-
`,
        { title: `${title} — state` },
      )
    ).path,
  );

  created.push(
    (
      await writeDoc(
        `projects/${slug}/conventions.md`,
        `# Conventions

_How we build here. Rules an agent must follow in this project._

## Code

-

## Branching / commits

-

## Testing / verification

-

## Things that always go wrong (read this)

-
`,
        { title: `${title} — conventions` },
      )
    ).path,
  );

  created.push(
    (
      await writeDoc(
        `projects/${slug}/glossary.md`,
        `# Glossary

| Term | Meaning |
|------|---------|
`,
        { title: `${title} — glossary` },
      )
    ).path,
  );

  return created;
}
