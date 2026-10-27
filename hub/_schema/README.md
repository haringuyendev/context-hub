# Hub schema

Every file is markdown with optional YAML frontmatter. Folders starting with `_` or `.` are ignored by the hub.

```
hub/
  org/                         cross-project: people, systems, policies
  projects/<slug>/
    index.md                   1 page: what, why, goals, links, people   (frontmatter: title, status, summary, owner, repo, stack, tags)
    state.md                   what is happening RIGHT NOW: in progress, blockers, next
    conventions.md             rules agents must follow in this project
    glossary.md                domain terms
    decisions/NNNN-slug.md     ADR: Context / Decision / Alternatives / Consequences
    log/YYYY-MM-DD.md          journal: one "## HH:MM — author" entry per session
    *.md                       any other note (listed in brief, fetched on demand)
```

Rules of thumb
- `state.md` is overwritten (keep it current). `log/` is append-only (history).
- A decision is never edited after acceptance; supersede it with a new one.
- Write for a reader with zero context: full names, links, dates.
