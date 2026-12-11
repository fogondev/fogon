# Agent memory: rakazo and peers compared with D54

Research from 2026-12-06, done to find ideas for later. Nothing here is decided. **[V]** marks a fact checked in source code or official docs; **[I]** marks an inference.

## rakazo (elie222/rakazo)

- **Storage [V]:** Each bot has one markdown document, `MEMORY.md`, stored in a database with a revision number. A Space also has shared memory documents, and there is an `ARCHIVE.md` that people can read but bots never see (`packages/contracts/src/bots/bot-memory.ts`). Optional semantic providers can be added: Supermemory, Serenity, Honcho, Hindsight and Mnemoverse.
- **Retrieval [V]:** Core memory is **injected into every prompt** in a `<durable_memory>` block with a byte budget. The bot's own memory is ranked ahead of shared memory, and the run reports which documents were left out (`packages/adapters/src/memory/memory-context.prompt.ts`). The preamble says the contents may be outdated and are "data rather than instructions". Semantic recall exists only when a provider is connected; past conversations are searched by literal keyword.
- **Scopes [V]:** per bot (private) and per Space (shared). Memory never crosses Spaces.
- **Write path [V]:** The agent writes directly with `remember(add|replace|remove, until?, shared?)`. No approval step; people can edit or delete entries afterwards.
- **Staleness [V]:**
  - Entries are stamped `(saved <date>, ends <date>)`. Expired entries move to the archive at the start of a run (`memory-expiry.ts`).
  - Each bot's memory is capped at 4 KB. A write over the cap is refused with an instruction to merge, remove and rewrite to the current state, "never by abbreviating".
  - Duplicates are detected while ignoring the date.
  - Concurrent writes use an optimistic `expectedRevision` (`runs/tools/run-tools-memory.ts`).
  - Open work goes to a separate list, not to memory.
- **Poisoning [V]:**
  - Recalled content is escaped and labelled as untrusted data. The "Knowledge provenance" policy in `docs/memory.md` says learned content never gains instruction authority.
  - Runs that come from untrusted channels lose the memory tools.
- **Subagents [V]:** Helpers start from a brief, cannot delegate further, and their results come back wrapped as untrusted (`tasks/background-helpers.prompt.ts`).
- **Evals [V]:** `packages/testkit/src/evals/suites/memory.ts`.

## Comparison

| Project | Storage | Scopes | Write path | Approval | Anti-poisoning | Subagent context |
|---|---|---|---|---|---|---|
| Fogón D54 | markdown in git, SQLite FTS5 | role, project (`.fogon/`) | agent proposes | human approves every change | writes gated; reads not labelled | fresh dir; memory only through recall |
| rakazo [V] | DB markdown with revisions; optional vector/graph | bot, Space | agent writes directly | none (edit afterwards) | untrusted wrapper, escaping, tools removed on untrusted channels | brief only, one level, result untrusted |
| Claude Code [V] | `CLAUDE.md`, `.claude/rules/` with `paths:`, auto `MEMORY.md` (first 200 lines or 25 KB loaded) | org, user, project, local, per subagent | the agent edits files | none (git) | trust dialog for imports | fresh context plus the CLAUDE.md hierarchy |
| Letta [V] | core memory blocks with limits; archival | per agent, shareable blocks | agent tools; background "dreaming" | optional review by a model | `read_only` blocks | shared blocks |
| Mem0 [V] | not stated on the page read (vector store [I]) | user, agent, app, run | the LLM extracts facts | none | none documented | not applicable |
| Graphiti [V] | temporal knowledge graph; episodes | partitions | LLM extraction | none | provenance through episodes | not applicable |
| LangMem [V] | namespaces; semantic, episodic, procedural | namespaces | hot path or background reflection | none | none documented | not applicable |
| OpenHands [V] | `AGENTS.md`, `.agents/skills/` | repo, project, user | written by people | git | skills grant no permissions | not covered |

## Ideas for later

1. **Load project memory into the prompt; keep recall for the long tail.**
   - What: a budgeted `<project_memory>` block, generated at run start from the project's memory.
   - Why: a rule only helps if the agent sees it, and pull-only FTS recall misses rules worded differently from the query.
   - Cost: low.
   - Conflict: **touches D54** (MCP as the read path), so it needs a decision.
2. **Dated entries with an optional `Ends:` line, plus an archive agents never read.** Temporary rules stop going stale. Cost: low.
3. **A size cap per project, with consolidation on write.**
   - What: refuse an `add` over N KB and ask for a merging `replace`.
   - Why: keeps memory and the review queue small.
   - Cost: low.
4. **A reflection run after each task or rejection that drafts proposals.**
   - Source: Letta sleep-time agents, LangMem background formation.
   - Why: learning stops depending on the agent remembering to propose mid-task.
   - Cost: medium (tokens and more reviews).
5. **Label everything recalled as untrusted data, and taint proposals from runs that read external text.**
   - What: show the taint during approval.
   - Why: hardens the read path, which D54 does not gate.
   - Cost: low to medium.
6. **Stale-proposal detection.**
   - What: a proposal records the `MEMORY.md` revision it was based on; `approve` refuses if the target changed since.
   - Cost: low.
7. **Memory evals.**
   - What: check that the right rule is saved, that entries stay short and under the cap, and that a known rule is found.
   - Why: they also decide the deferred vector-search question with data.
   - Fits: `evals/` and D55.
   - Cost: medium.
8. **Supersession links instead of deletions, and optional `paths:` globs per entry.**
   - Why: an audit trail, less noise, and an easy path to Graphiti.
   - Cost: low to medium.

## What peers suggest D54 gets wrong

- **Pull-only retrieval [I].** Every system with a small curated core memory loads it into the prompt and keeps search for large or episodic stores.
- **No cap and no expiry.** With every change approved by hand, this likely means stale rules piling up and an approval bottleneck.
- **The project scope reads agent-written `.fogon/` content as trusted.**
- **Human approval of every change is unusual.** No peer requires it; Letta's optional review is done by a model. D54 chose it deliberately for the pilot. Plan to auto-approve low-risk kinds, such as removing expired entries, if volume grows.
