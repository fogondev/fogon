# ADR-001: Brasa, the brigade's memory and context layer

- Status: **accepted** on 2026-12-07 by Andrew, recorded as D62–D65 in `docs/DESIGN.md`.
- Date: 2026-12-07
- Authors: Andrew and his assistant
- Related: D9, D10, D13 and D54 in `docs/DESIGN.md`; FOGO-78 (memory v2); `docs/research/agent-memory.md`
- Numbering: this ADR series lives in `docs/adr/` and is separate from the brigade's ADRs in `.fogon/adr/`.

## Summary

Fogón gets a memory and context module of its own, named **Brasa**. "Brasa" is the glowing coal that keeps the fire's heat after the flames are gone, which is what memory is to a brigade.

Brasa:
1. **Stores** the memory in one SQLite database. There are no markdown files and no git repository.
2. **Keeps three tiers** (short, medium and long term), each with its own lifetime. Dead entries move to an archive that agents never read.
3. **Learns by itself from evidence.** The workflow's verdicts (gates, CI, QA, merges) decide what is promoted, not the agent's own opinion and not a human approval. The human can **see** and **forget**, never has to approve. A shadow-mode period proves this before human approval is switched off.
4. **Assembles a context pack** for each agent at the start of each run, under a token budget per role. Every item carries its source and is framed as data, not instructions.
5. **Is built to be extracted:** a set of Rust crates that know nothing about Fogón, Multica or Claude Code. Fogón plugs into it with adapters, so Brasa can later ship on its own for other agent systems.

**Not adopted:** Engram, Cognee and Graphiti as backends. Graphiti stays an option for later, as a Brasa storage or index adapter, if measurements ever show full-text recall missing facts.

## Evidence

Measured on the live brigade on 2026-12-07, over 60 recent runs.

**The memory is barely seen.**
- Only 6 of 60 runs (10 %) called `memory_recall`. The Developer and DevOps never called it.
- All approved memory for five roles is about 5.9 KB (about 1,500 tokens) in 14 entries.

**Human approval is a bottleneck.** The agents propose regularly (24 proposals in those runs), and 26 proposals are pending.

**Rereading is the main cost.**
- On FOGO-85 the Architect used 50 M cache-read tokens in 7 runs. One run had 247 steps, including 34 reads of the spec (88 KB), the contract (69 KB) and ADR 0015 (35 KB).
- The comment thread was only about 20 k tokens.
- In 60 runs, agents read design documents 58 times and read issues with the CLI 113 times.

**Context errors happen.** The Chief of Staff reported FOGO-86 as "at the pass" from a pull request's green checks, while the issue had been sent back.

## Options evaluated

| | A. Keep D54 (markdown in git, pull, human approval) | B. Engram | C. Cognee | D. Graphiti | **E. Brasa** |
|---|---|---|---|---|---|
| Agents see their memory | about 10 % of runs | pull only | pull only | pull only | **every run (push)** |
| Cuts rereading | no | no | no | no | **yes (task pack, spec slices)** |
| What the user must set up | a memory repo (local git) | +30 MB binary | Python plus about 60 dependencies | Python, a graph DB, an LLM key | **nothing** |
| LLM cost to store | none | none | yes, or demo quality | yes, every ingest | **none (rules in Rust)** |
| Learns without the human | no | yes, but with no evidence check | yes, by LLM extraction | yes, by LLM extraction | **yes, by verified outcomes** |
| Freshness | none | review dates | partial | best (bi-temporal) | **lifetimes per tier, archive, supersedes** |
| Can become a product | — | already one (MIT, bus factor about 2) | already one | already one | **designed for it** |

### Engram

Facts from its source code at v3.7.2.

**What works:**
- It is pure Go, a static 30 MB binary with no CGO, built for every desktop OS.
- `engram mcp` runs stdio MCP with no daemon and no port, so it is feasible as a Tauri sidecar.
- MIT license.

**Why it does not fit:**
- **No agent or role identity.** Namespaces leak through `all_projects`, `global` and `mem_list_projects`.
- **Agents write directly** ("call this PROACTIVELY"), with no evidence check and no approval.
- **No untrusted-data label** on what recall returns.
- **No per-entry author.**
- **Risky to depend on:** the schema changes often, the bus factor is about 2, and some MCP tests failed locally.

**Ideas to borrow:**
- a trigram FTS5 tokenizer for code identifiers;
- recency and pin boosts;
- typed relations between entries.

### Cognee and Graphiti

Both need a Python runtime inside a Rust and Tauri `.dmg`, which conflicts with D56.

- **Cognee** is the lighter one to run (it defaults to embedded storage), but it has about 60 core dependencies, and without an LLM its extraction is a demo.
- **Graphiti** has the best temporal model (`valid_at`, `invalid_at`, episodes), but it needs a graph database and an LLM plus embeddings on every ingest.

Neither fixes the measured problems, because both are still pull-only.

## Brasa: design

### Concepts (generic, so another product can use them)

| Concept | Meaning | In Fogón |
|---|---|---|
| `Space` | An isolated memory world | One Fogón installation, or a project |
| `Profile` | Who learns: a kind of agent sharing what it learns | A role (`ciso`, `architect`, ...), D13 |
| `Agent` | A concrete instance writing notes | A Multica agent |
| `Task` | A unit of work with a start and an end | An issue |
| `Outcome` | A verifiable result of a task | A gate verdict, CI result, QA result, merge, or human decision |
| `Source` | Where a piece of text came from, and whether it is trusted | Own run, project repo, member comment, external text |

### The three tiers

| | Short term (`working`) | Medium term (`episodic`) | Long term (`semantic`) |
|---|---|---|---|
| What | Working notes of the current task | Facts and lessons from recent tasks | The profile's rules: how to do its job well |
| Written by | The agent, freely | Brasa, at task close, from the agent's reflection | Brasa, by **promotion** only |
| Requires | Validation only | An `Outcome` of that task supporting it | The promotion rule below |
| Lifetime | Until the task closes | 45 days by default; each confirmed use extends it | No expiry; size cap per profile |
| Seen by | Agents on that task | The profile, within the project | The profile, across projects (portable) |
| When it dies | Archived at task close | Archived when it expires unused | Archived when the user forgets it or a better rule supersedes it |

**Working to episodic.** At task close the agent writes a short reflection (Fogón's roles already do). Brasa keeps it as episodic only if it cites an `Outcome` of that task, for example "the CISO rejected X, the fix Y was approved" or "CI failed on Z, fixed by W". With no supporting outcome it dies with the task.

**Episodic to semantic** (deterministic, in Rust, no LLM). An entry is promoted when all of these hold:
- it was confirmed by **3 distinct tasks**, or by **2 gate outcomes**;
- no live entry contradicts it;
- none of its supporting runs is **tainted** (see Defenses).

**Consolidation.** When the semantic tier of a profile reaches its cap (4 KB to start), the next run of that profile must merge similar entries with the `consolidate` tool. Brasa accepts the result only if it is shorter and every replaced entry is accounted for, either kept in substance or superseded.

**Reinforcement and decay.**
- Using an episodic entry in a task that ends well extends its life.
- A semantic entry contradicted by later outcomes is flagged and stops being pushed until it is resolved.

### Defenses (they replace human approval)

1. **Taint by source.** If a run read untrusted text (a comment or attachment from someone who is neither a member nor an agent, a web page, a fork's pull request, or an attachment from an agent whose role can read outside text, today `network: true`; D67), nothing it learned is promoted to semantic automatically. This is the main defense against someone trying to teach the brigade something malicious.
2. **Content validation.** Fogón's existing rules apply: length limits, no hidden Unicode, no commands, URLs or secrets. In addition, entries about permissions, the guard, credentials or skipping gates are always refused.
3. **Memory never commands.** Packs are framed as data that may be outdated. They cannot override a role's instructions or the guard.
4. **Rate limits.** A maximum number of notes per run and a cap per profile. Contradictions go to quarantine, not to the pack.
5. **Eval safety net.** The benchmark runs periodically with memory and without it. If memory makes results worse, Brasa rolls back promotions to the last good measurement, using the event log.
6. **Shadow mode first.** For two weeks Brasa decides but does not apply, and the human keeps approving. Human approval is switched off only if Brasa's decisions match the human's in the large majority of cases (target: 90 % or more, with no harmful entry promoted).

### Storage: one SQLite database

A separate `memory.db`, not `state.db`, so general state can move to Postgres later without FTS5 (DESIGN.md). It runs in WAL mode.

| Table | Content | Read by agents |
|---|---|---|
| `entries` | Live memory: tier, profile, space, text, sources, outcomes, `valid_until`, `supersedes`, pins | **yes**, through the pack and search |
| `entries_fts` | FTS5 index over live entries, trigram tokenizer | yes, through search |
| `archive` | Dead entries, with reason and date | **never** |
| `events` | Append-only log: written, promoted, consolidated, archived, forgotten, pinned, rolled back; who and why | no (audit, and the "what my agent learned" history) |
| `quarantine` | Contradictions and tainted candidates | no |
| `shadow` | During shadow mode, what Brasa would have done | no |

- **Backups:** automatic online backups (the SQLite backup API) to a configurable directory, keeping the last N.
- **Export:** `export` writes **only live, untainted semantic and episodic entries** as Markdown or JSONL. The secret scanner runs first, and local paths and user names are stripped. `import` reads that format back.
- **Git is optional.** A user who wants to version memory can commit the export. Brasa never requires a repository.

### Context assembly

At the start of each run, Brasa builds one **context pack** for the profile and the task.

| Source | Push or pull |
|---|---|
| Semantic memory of the profile | **push all** (it has a cap) |
| Episodic memory linked to this task or project | push the best within budget; pull the rest |
| Working notes of this task | **push** |
| Host sources (from Fogón: task brief, thread digest, decisions index, spec slice) | push a slice; pointers (`path:line`, ids) for the rest |

- **Budget per profile:** tokens per role, with starting values from 4 k (Chief of Staff, DevOps) to 12 k (Architect), configurable.
- **Ranking:**
  1. must-include items;
  2. items linked to the task;
  3. items newer than the last handoff;
  4. FTS score against the task.

  An item that does not fit becomes a one-line pointer, never truncated text.
- **Provenance on every item,** for example `[semantic · ciso · FOGO-80 · confirmed by 3 tasks · 2026-12-06]`.

### Architecture: crates

Brasa lives in the Fogón workspace for now, under `crates/brasa/`. Its crates **never depend on any `fogon-*` crate**: an architecture test and `cargo deny` enforce it. That keeps extraction to a new repository a copy, not a refactor.

| Crate | Role | I/O |
|---|---|---|
| `brasa-core` | Domain (tiers, entries, outcomes, sources, taint), rules (promotion, decay, consolidation checks, validation), use cases, ports (`MemoryStore`, `ContextSource`, `Clock`, `EvidenceProvider`) | none |
| `brasa-sqlite` | `MemoryStore` adapter: schema, migrations, FTS5, archive, events, backups | SQLite (`sqlx`, already approved) |
| `brasa-mcp` | MCP server for agents (rmcp, stdio): `remember` (working note), `recall`, `context_pack`, `reflect` (at task close), `consolidate` | stdio |
| `brasa-cli` | `brasa` CLI for people: `show` (the three tiers), `forget`, `pin`, `export`, `import`, `backup`, `shadow report`, `doctor` | terminal |

Fogón plugs in through adapters on its side:

| Fogón crate | What it does |
|---|---|
| `fogon-brasa` | Implements `EvidenceProvider` (gate verdicts, CI, QA and merges, through the `Orchestrator` port) and Fogón's `ContextSource`s (task brief, thread digest, `D#` index, spec slices). Maps role to profile and issue to task. Replaces `fogon-markdown-memory` behind `MemoryPort`. |
| `fogon-mcp` | Keeps being the single MCP server agents see (D9). It serves Brasa's tools for the agent's role. |
| `fogon-cli`, app | `fogon memory ...` wraps `brasa-cli`. The app shows the "what your brigade knows" screen through `fogond`. |

**Core traits (sketch):**

```rust
// brasa-core
pub trait MemoryStore {            // implemented by brasa-sqlite
    async fn write(&self, entry: NewEntry) -> Result<EntryId, StoreError>;
    async fn live(&self, query: &Query) -> Result<Vec<Entry>, StoreError>;
    async fn archive(&self, id: EntryId, reason: ArchiveReason) -> Result<(), StoreError>;
    async fn record(&self, event: Event) -> Result<(), StoreError>;
    // ... promote, supersede, quarantine, shadow, backup
}

pub trait EvidenceProvider {       // implemented by the host (Fogón: gates, CI, QA, merges)
    async fn outcomes(&self, task: &TaskRef) -> Result<Vec<Outcome>, EvidenceError>;
}

pub trait ContextSource {          // implemented by Brasa (memory) and by the host (issues, specs)
    fn name(&self) -> &'static str;
    async fn gather(&self, request: &ContextRequest) -> Result<Vec<ContextItem>, ContextError>;
}

pub struct Brasa<S: MemoryStore, E: EvidenceProvider, C: Clock> { /* rules + sources */ }
impl<S, E, C> Brasa<S, E, C> {
    pub async fn note(&self, note: WorkingNote) -> Result<EntryId, BrasaError>;
    pub async fn close_task(&self, task: TaskRef, reflection: Reflection) -> Result<CloseReport, BrasaError>;
    pub async fn context_pack(&self, request: ContextRequest) -> Result<ContextPack, BrasaError>;
    pub async fn sweep(&self) -> Result<SweepReport, BrasaError>;   // expiry, promotion, decay
    pub async fn forget(&self, id: EntryId, reason: Reason) -> Result<(), BrasaError>;
}
```

**Engineering standards:**
- The rules are pure functions, unit-tested with a fake clock.
- Property tests cover promotion and decay invariants. For example: a tainted entry is never promoted, and an archived entry never reaches a pack.
- The SQLite adapter is tested on a real temporary database, including migrations.
- The MCP server is tested end to end, as `fogon-mcp` is today.
- The architecture test forbids `brasa-*` → `fogon-*` dependencies.
- Same license as Fogón: `MIT OR Apache-2.0` (D43).

**Documentation:**
- `crates/brasa/README.md`: what Brasa is, its concepts, and a five-minute quick start.
- `docs/brasa/`:
  - concepts and lifecycle, with a diagram of the three tiers;
  - the rules with their numbers;
  - the defenses;
  - the MCP tools with examples;
  - a guide for agents: what to note, when to reflect, how to read a pack;
  - the CLI;
  - the export format;
  - how to embed Brasa in another product.
- Rust docs on every public item.

## Plan

**Proposed priority: Brasa before resuming the desktop app work.**

Reasons:
1. **The brigade builds Fogón (dogfooding).** A brigade that sees its memory and stops rereading builds everything after this faster and cheaper. On design issues the measured waste is tens of millions of tokens.
2. **The thesis can be tested.** Today memory reaches 10 % of runs, so "agents improve with use" cannot be tested at all.
3. **The app needs it anyway.** The app's "what your brigade knows" screen and the chat's context both depend on Brasa.

**Cost of this choice:** the desktop app starts later, by the duration of steps 1–4 below. Two things limit that cost:
- **shadow mode (step 5) runs in the background**, so app work resumes when step 4 ends, not after the two weeks of shadow mode.

| Step | Scope | Exit |
|---|---|---|
| 0. Verify | Which channel reaches the model at run start: MCP `initialize` instructions or a generated `CLAUDE.md` in the role's `CLAUDE_CONFIG_DIR`. Size limits. | A test run shows the block in the agent's context |
| 1. Core and storage | `brasa-core` (domain, rules, ports) and `brasa-sqlite` (schema, FTS5, archive, events, backups), with tests | Rules and storage pass unit, property and real-database tests |
| 2. Agents and people | `brasa-mcp` and `brasa-cli`; `fogon-brasa` (evidence from gates, CI, QA and merges; role to profile); migration of today's 14 entries and 26 pending proposals; `fogon-markdown-memory` retired | Agents use the Brasa tools in real runs; the old git repo stays read-only |
| 3. Context packs | The pack in every run: semantic push, working notes, task brief, thread digest, decisions index, budgets per role | 100 % of runs receive a pack within budget |
| 4. Spec slices | The `SpecSlice` source; the Architect writes specs per part | Architect and Developer runs read slices, not whole specs |
| 5. Shadow mode (2 weeks, in the background) | Brasa decides and logs; the human still approves; weekly comparison report | Agreement of 90 % or more and no harmful promotion; then human approval is switched off |
| 6. Docs and packaging readiness | README, `docs/brasa/`, examples, a standalone usage example outside Fogón | Someone can embed Brasa from the docs alone |

**Who builds it:** the brigade, as with every Fogón feature. Andrew and his assistant own this ADR and the role-text changes (D46). One sub-issue per step goes through the normal gates.

## How to measure

**Run-log metrics**, the same script as the evidence above, taken before and after each step:

| Metric | Baseline (2026-12-07) | Target |
|---|---|---|
| Runs that receive the profile's memory | 10 % | 100 % |
| Design-document reads per Architect run | about 5.6 | at most 2 |
| Cache-read tokens per Architect run on a design issue | about 7 M | −50 % |
| CLI issue reads per run | about 1.9 | −50 % |
| Human memory decisions pending | 26 | 0 (after shadow mode) |
| Gate rejections repeating a lesson already in memory | not yet counted | 0 |

**Benchmark.** Run the eval harness (D55, `fogon-evals`, E3b container) on 3 to 5 real fogon.dev tasks, with Brasa and without it:
1. a small Developer feature;
2. a CISO review that hits a known rule (FOGO-80 class);
3. an Architect design on a large spec (FOGO-85 class);
4. a Chief of Staff status question (the FOGO-110 error);
5. a DevOps integration with a failing check.

Compare the grader's pass rate, tokens and steps per run, and findings that repeat or are missed.

## Decisions (accepted 2026-12-07)

- **D62:** the memory is Brasa, a Fogón module in Rust with no Fogón dependencies, ready to be extracted later. It is one SQLite database with tiers, an archive and an event log. Markdown and the git repository go away; git is optional, through `export`. This replaces D10 and D54 in what concerns storage.
- **D63:** memory has three tiers (short, medium and long term). Promotion is decided by verified outcomes of the workflow, by deterministic rules, with taint by source, content validation and an eval safety net. Human approval is switched off after a shadow period that proves agreement. The human can see, forget and pin. This replaces the human approval of D13 and D54.
- **D64:** each run receives a context pack within a token budget per role, with provenance on every item, framed as data. This replaces D54's pull-only read path.
- **D65:** Brasa goes first. All other work is paused, including FOGO-85 (its design PR #66, approved by the CISO, is parked), FOGO-83, FOGO-89 and the desktop app, until Brasa works and the brigade uses it. Shadow mode runs in the background after that.
- **Engram, Cognee and Graphiti are not adopted.** Graphiti remains a possible future Brasa adapter (D10's v2 idea, reframed).
