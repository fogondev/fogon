# FOGO-58: Memory MCP server — `fogon-memory` with the markdown backend

Status: **draft, waiting for the human's decisions** on ADRs 0007 to 0010 (all `proposed`; renumbered from 0006–0009 on 2026-12-06 at the human's request, FOGO-59). This spec is written
for the recommended option of each ADR; it is updated to the human's choices before design review.
Contracts: `.fogon/contracts/fogon-memory-mcp.yaml` **1.0.0 (new, draft)**: the MCP tools the agents see. No HTTP
endpoint is added or changed; `multica.yaml` 1.2.1 is unchanged.
ADRs: 0007 MCP library (`rmcp`), 0008 search index, 0009 memory repo / commits / approval / migration, 0010 how the
server is started per agent.
Depends on: FOGO-26/29 (role permissions install, the guard), FOGO-54 (conventions for host probes with
`std::process`).
New production dependencies (pending ADR 0007): **`rmcp` 3.12.1** (`server`, `transport-io`, `macros`; 24 new lock
entries, no license exception) — the MCP protocol for `fogon-mcp`, as D30 already names. Reused, already approved:
`sqlx` in a second crate (ADR 0008, for the in-memory FTS5 index), `tokio`, `serde`, `serde_json`, `thiserror`,
`async-trait`, `clap`, `uuid`. Development-only: none new.
Quality gate changes: none.

## Problem

Roadmap Phase 2: "Memory MCP server (`fogon-mcp`, `fogon-markdown-memory`)". `docs/DESIGN.md` (D9, D10, D13, D30,
"Memoria", `MemoryPort` in "Puertos") wants one MCP server, `fogon-memory`, as the only memory surface the agents
see, behind a `MemoryPort`, with a markdown-in-git backend, per-role memory shared by all agents of the role with the
contributing agent and task recorded, project memory, and a propose → human approve/reject cycle.

What exists today:

- The brigade's memory is the hand-made repo `fogondev/brigade-memory`: one `roles/<role>/MEMORY.md` per role (zero
  entries as of 2026-12-06, no pull requests ever), and each `ROLE.md` tells the agent to read its `MEMORY.md` and to
  propose lessons by pull request. Agents edit memory files by hand.
- `crates/fogon-mcp` parses `--help` and nothing else; `crates/fogon-markdown-memory` is empty;
  `fogon-core::memory::domain` has only a `MemoryScope` enum (`Role`, `Project`, `Episodic`).

## Scope (the MVP)

1. **Recall of role memory** through MCP: an agent gets its role's entries, all of them or the best matches of a
   query.
2. **Recall of project memory**: the same tool searches the project's `.fogon/` (scope, specs, ADRs, contracts,
   reviews) in the agent's checkout, read-only.
3. **Propose**: an agent proposes adding, replacing or removing an entry of its own role's memory, and lists its
   role's pending proposals.
4. **Decide**: the human lists, reads, approves or rejects proposals, and forgets an entry, with `fogon memory`.
   Every write is a commit in the local memory repo with the agent and task recorded (D13).
5. **Startup**: `fogon permissions install` writes each role's MCP server configuration (ADR 0010).

## Non-goals

- Episodic memory (`episode:<agent>`) and `MemoryPort::remember`: the port gets the method when a task needs it
  (the trait has no implementor outside the workspace, so adding it later breaks nobody). Follow-up issue.
- Writing project memory through MCP. Project memory is `.fogon/`, written by the roles as artifacts in their branches
  and reviewed in pull requests; the server only reads it.
- Vectors / embeddings (ADR 0008 option C), Graphiti or any other backend (Phase 4).
- Skills as memory (D10 "un cambio a su `MEMORY.md` o una skill nueva"): proposals change `MEMORY.md` entries only.
- Fetching, pulling or pushing the memory repo; any network access (ADR 0009).
- `fogon sync` managing Multica `custom_args`/`mcp_config` (ADR 0010: the human sets `--mcp-config`).
- The desktop app's decision inbox; it will call the same use cases.
- **Rollout to the live brigade**: no change to `fogondev/brigade-memory`, to `roles/` or `tools/roles/`, or to the
  agents' Multica configuration in this feature. See "Rollout" for the human's checklist.

## Behavior

### Identity and configuration

`fogon-mcp serve --role <role> --agent <name> --memory <path> [--project-dir <path>]`

- `--role` must be a role id (`^[a-z][a-z0-9-]{0,31}$`) with an existing `roles/<role>/MEMORY.md` in the memory repo;
  otherwise the process writes one line to stderr and exits 2 before speaking MCP.
- `--agent` must be a valid Fogón name (the `shared::domain::Name` rules).
- `--memory` must be a git working copy (`git -C <path> rev-parse --show-toplevel` equals the canonical path).
- `--project-dir` defaults to the current directory (the agent's task checkout). Project memory is read from
  `<project-dir>/.fogon/` when it exists; otherwise the project scope is empty with a note.
- Every tool acts on the server's own role. No tool argument can name another role, agent or path.
- stdout carries only MCP messages; diagnostics go to stderr. No network listener is ever opened.

`fogon memory` (human CLI, in `fogon-cli`, runs the use cases in process, D41) takes `--memory <path>`, default
`$FOGON_MEMORY_PATH`, then `$HOME/.fogon/memory`.

### Memory repo format (ADR 0009 option A)

```text
<memory>/
├─ roles/<role>/MEMORY.md     # today's format, unchanged
└─ proposals/<uuid v7>.json   # one pending proposal per file (created on first proposal)
```

`MEMORY.md` is parsed as: a preamble (everything before the first line that starts with `## `), then entries. An entry
is a `## <title>` line followed by its body lines up to the next `## ` line or end of file. The last body line that
matches `^Source: (?<agent>[^,]+), (?<task>[^,]+), (?<date>\d{4}-\d{2}-\d{2})$` is the entry's source and is not part
of the body. Lines inside an HTML comment (`<!-- ... -->`, as the entry-format template in the preamble) are preamble,
never entries. An entry's slug is defined in the contract (`Ref`). Two entries with the same slug in one file are a
format error reported by `recall` as a note and by `approve` as a refusal (approve never creates a duplicate).

Writing an entry renders exactly:

```markdown

## <title>
<body lines>
Source: <agent>, <task>, <YYYY-MM-DD of approval>
```

Appended at the end for `add`; in place for `replace` (title, body and Source are replaced; the Source names the new
proposer); `remove` deletes the entry's lines and one preceding blank line. The preamble and every other entry are
kept byte for byte.

Proposal file (`serde_json`, pretty-printed, keys in this order):

```json
{
  "id": "0193a8c4-...",
  "role": "architect",
  "kind": "add",
  "title": "Resolve the dependency tree before proposing options",
  "body": "Run cargo tree and cargo deny in a scratch worktree...",
  "target": null,
  "reason": "In FOGO-15 ...",
  "agent": "Architect",
  "task": "fogon/FOGO-58",
  "created_at": "2026-12-06T12:00:00Z"
}
```

### Commits

All git calls are `git -C <memory> -c core.hooksPath=/dev/null -c commit.gpgsign=false ...` through
`std::process::Command` with an argument array (never a shell), `GIT_TERMINAL_PROMPT=0`, inside
`tokio::task::spawn_blocking`. The commit author is the git identity configured for the user running the command.
Every write holds an exclusive lock on `<memory>/.git/fogon-memory.lock` (`std::fs::File::lock`) from reading the
files to the end of the commit, and stages only the paths it changed (`git add -- <paths>`; never `-A`). A write
first checks that those paths have no uncommitted changes and refuses otherwise ("memory repo has uncommitted
changes in <path>; commit or discard them first").

| Operation | Files | Commit message |
| --- | --- | --- |
| propose | add `proposals/<id>.json` | `memory(<role>): propose <kind> "<title or target>"` + trailers `Proposal: <id>`, `Proposed-by: <agent> (<role>)`, `Task: <task>` |
| approve | change `roles/<role>/MEMORY.md`, delete the proposal | `memory(<role>): <kind> "<title or target>"` + `Proposal`, `Proposed-by`, `Task`, `Decision: approved` |
| reject | delete the proposal | `memory(<role>): reject proposal <id>` + `Proposal`, `Proposed-by`, `Task`, `Decision: rejected`, `Reason: <reason>` |
| forget | change `roles/<role>/MEMORY.md` | `memory(<role>): forget "<title>"` + `Ref: <ref>`, `Decision: forgotten`, `Reason: <reason>` |

Titles in commit subjects are cut to 72 characters; trailer values have newlines replaced by spaces.

### MCP tools (contract `fogon-memory-mcp.yaml` 1.0.0)

**`memory_recall { query?, scopes?, limit? }`**

- Without `query`: every entry of the role's `MEMORY.md`, in file order, up to `limit` (default 10, max 50); a note
  says how many were left out. Project scope is not listed without a query.
- With `query`: the query is split into words (Unicode letters and digits); each word becomes an FTS5 quoted term
  (`"word"`, inner quotes doubled) joined with `OR`; no other input reaches the `MATCH` expression. Results are
  ranked with `bm25()` across the requested scopes, best first, up to `limit`. A query with no words returns no hits
  and a note.
- Index (ADR 0008 option A): one in-memory SQLite database per server process with an FTS5 table
  (`tokenize = 'porter unicode61 remove_diacritics 2'`) over: role entries (title, body) and project items. It is
  built on the first recall and rebuilt when the fingerprint (sorted list of path, size, modification time of every
  source file) changes; the fingerprint is computed on every recall.
- Project items: files under `<project-dir>/.fogon/` matching `scope.md`, `specs/*.md`, `adr/*.md`, `reviews/*.md`,
  `contracts/*.yaml`. Markdown files are split into one item per `## ` section (text before the first `## ` is one
  item titled by the file's `# ` heading or file name); YAML files are one item each. `tmp/` is never read. Files
  over 256 KiB, non-UTF-8 files and symbolic links (files or directories) are skipped, and the paths skipped are
  counted in one note. Every path read is checked to stay under the canonical `<project-dir>/.fogon/`.

**`memory_propose { kind, title?, body?, target?, reason, task }`** → validates (see "Error cases"), writes the
proposal file and commits it; returns the proposal summary. Before validation, input text has `\r\n` turned into
`\n`, and every control character other than `\n` and `\t` removed (so no terminal escape reaches the human's
screen); trailing whitespace of every line is trimmed. The proposal stores the server's `--role` and `--agent`.

**`memory_proposals {}`** → pending proposals of the server's role, oldest first.

### Human CLI: `fogon memory`

| Command | Output (stdout) | Exit |
| --- | --- | --- |
| `fogon memory proposals [--role <role>]` | one line per pending proposal: `<id>  <role>  <kind>  <agent>  <task>  <title or target>`, oldest first; `no pending proposals` when empty | 0 |
| `fogon memory show <id>` | the proposal's fields, its reason, and the exact change to `MEMORY.md` as a unified diff (`--- a/roles/<role>/MEMORY.md`, `+++ b/...`) computed without writing | 0; 1 when unknown |
| `fogon memory approve <id>` | `approved <id>: <kind> "<title>" in roles/<role>/MEMORY.md (commit <short sha>)` | 0; 1 on refusal |
| `fogon memory reject <id> --reason <text>` | `rejected <id> (commit <short sha>)` | 0; 1 when unknown |
| `fogon memory forget <ref> --reason <text>` | `forgot <ref> (commit <short sha>)` | 0; 1 when unknown |

`approve` re-validates the proposal against the current `MEMORY.md` (the target may be gone, the title may now
collide) and refuses with the reason, leaving the proposal pending. `--reason` is required, 1 to 500 characters.
Agents never get these commands: `fogon` is not in any role's command allowlist, and the MCP server has no decision
tool.

### Port and layering (D42)

`fogon-core::memory`:

- `domain`: `RoleId`, `MemoryRef`, `Entry { title, body, source: Option<EntrySource> }`, `EntrySource { agent, task,
  date }`, `ProposalId` (UUID v7), `Proposal { id, role, change: Change, reason, agent, task, created_at }`,
  `Change::{Add { title, body }, Replace { target, title, body }, Remove { target }}`, `TaskKey`, `Hit`,
  `RecallQuery`. Pure parsing and rendering of the `MEMORY.md` format and the slug rule live here (no I/O), so the
  diff in `show` and the write in `approve` use the same function.
- `application`: `MemoryPort` (async trait):

```rust
#[async_trait]
pub trait MemoryPort: Send + Sync {
    async fn recall(&self, role: &RoleId, query: &RecallQuery) -> Result<Recall, MemoryError>;
    async fn propose(&self, proposal: Proposal) -> Result<ProposalSummary, MemoryError>;
    async fn proposals(&self, role: Option<&RoleId>) -> Result<Vec<Proposal>, MemoryError>;
    async fn approve(&self, id: &ProposalId) -> Result<Decided, MemoryError>;
    async fn reject(&self, id: &ProposalId, reason: &Reason) -> Result<Decided, MemoryError>;
    async fn forget(&self, target: &MemoryRef, reason: &Reason) -> Result<Decided, MemoryError>;
}
```

  plus use cases that validate input before calling the port (`propose_memory`, `approve_proposal`, ...), so the
  rules are tested once with a fake port. `remember` is not declared (non-goals).
- `fogon-markdown-memory`: `MarkdownMemory` implements `MemoryPort` over the memory repo (git CLI, file lock) and the
  project dir (read-only), with the FTS5 index.
- `fogon-mcp`: the `serve` subcommand, the `rmcp` server and the three tools mapping to the use cases.
- `fogon-cli`: `fogon memory ...`.
- `fogon-claude-code`: renders `mcp.json` per role in `permissions install`/`check`.

## Error cases

| Case | Where | Result |
| --- | --- | --- |
| `--role` without `roles/<role>/MEMORY.md`, bad `--agent`, `--memory` not a git working copy | `serve` start | stderr line, exit 2, nothing on stdout |
| `query` longer than 500, `limit` out of 1..50, unknown scope, extra field | recall | `isError: true`, field and reason |
| `MEMORY.md` unreadable or with duplicate slugs | recall | hits from what parsed, plus a note naming the file and problem |
| `kind` add/replace without `title` or `body`; replace/remove without `target`; add with `target` | propose | `isError`, the missing/extra field |
| `title` multi-line, under 3 or over 120 chars; `body` over 1000 chars or a line starting with `#`; `reason` empty or over 2000 | propose | `isError`, field and limit |
| `task` not matching the pattern | propose | `isError` |
| `target` not a `role:<own role>#<slug>` ref, or no such entry | propose | `isError: "target <ref> is not an entry of role <role>"` |
| `add` whose title's slug already exists | propose | `isError`, suggests `replace` with that ref |
| Same `kind`+`target`+slug already pending | propose | `isError`, the pending proposal id |
| 20 proposals already pending for the role | propose | `isError: "20 proposals are waiting for the human; try again after they are decided"` |
| Lock not acquired within 10 seconds | propose, approve, reject, forget | error "memory repo is busy", nothing written |
| Uncommitted changes in the paths to write | propose, approve, reject, forget | refusal naming the path, nothing written |
| `git` missing or a git command failing | any write | error with git's exit code and its first stderr line; the working copy is left as before (files restored if the commit failed) |
| Unknown proposal id / ref | CLI | exit 1, `no pending proposal <id>` / `no entry <ref>` |
| Proposal no longer applies at approve | CLI approve | exit 1 with the reason; proposal stays pending |
| Malformed proposal JSON in `proposals/` | proposals, show | listed as `<file>: unreadable (<reason>)`; approve refuses it; reject deletes it |

## Acceptance criteria

Each is checked by a test named in "How it will be tested".

Recall:
1. With a memory repo whose `roles/architect/MEMORY.md` has 3 entries, `memory_recall {}` on a server started with
   `--role architect` returns those 3 entries in file order with title, body without the Source line, `source.agent`,
   `source.task`, `source.date`, and refs `role:architect#<slug>`.
2. The entry-format HTML comment of today's `MEMORY.md` files (copied from `fogondev/brigade-memory` at `7954f8b` as a
   fixture) yields zero entries and no note.
3. `memory_recall {query: "dependency tree"}` ranks an entry whose title contains both words above one whose body
   contains one of them; an entry with neither word is not returned.
4. `memory_recall {query: "migracion"}` finds an entry containing `migración` (diacritics folded).
5. A query containing FTS5 or SQL syntax (`"a" OR b*`, `NEAR(`, `'; DROP TABLE x; --`) returns normally (hits or
   none) and never an error.
6. A server started with `--role developer` never returns an entry of `roles/architect/MEMORY.md`, for any input.
7. With `--project-dir` pointing to a checkout whose `.fogon/specs/X-1.md` has a `## Data model` section, a query for
   a word of that section returns a hit `project:.fogon/specs/X-1.md#data-model`; files under `.fogon/tmp/`, symbolic
   links and files over 256 KiB are never returned, and a symlink pointing outside `.fogon/` is skipped with a note.
8. Without `.fogon/` in the project dir, recall returns role hits and the note `project memory not available`.
9. A file changed between two recalls of the same server process is reflected in the second recall.
10. Recall over 2,000 role entries and 300 project files answers in under 500 ms on CI (index built), and under 100 ms
    when nothing changed.

Propose and list:
11. A valid `memory_propose` (add) creates exactly one file `proposals/<id>.json` with the server's role and agent
    (not any value from the input), creates one commit whose only change is that file and whose message carries
    `Proposal`, `Proposed-by: <agent> (<role>)` and `Task` trailers, and returns the summary with status pending.
12. Every row of the propose rows of "Error cases" returns `isError: true` and leaves `git status --porcelain` and
    `git rev-parse HEAD` unchanged.
13. Control characters (ESC, BEL, `\r`) in `title`, `body` or `reason` are absent from the proposal file.
14. `memory_proposals` returns only the server role's pending proposals, oldest first.
15. Twenty concurrent `memory_propose` calls from four server processes on the same memory repo produce 20 proposal
    files and 20 commits, with `git fsck` clean and no lost proposal (the pending limit raised for this test through
    a test-only constructor, not a flag).

Decide (CLI):
16. `fogon memory approve <id>` of an add proposal appends the entry rendered exactly as in "Memory repo format"
    (Source with the proposer, task and today's date), deletes the proposal file, keeps the preamble and the other
    entries byte for byte, and makes one commit with `Decision: approved`; the next `memory_recall` returns the entry.
17. Approve of a replace changes only the target entry; approve of a remove deletes only the target entry.
18. Approve of a proposal whose target was forgotten meanwhile exits 1, changes nothing and leaves it pending.
19. `fogon memory reject <id> --reason r` deletes only the proposal file and commits with `Decision: rejected` and
    `Reason: r`; `reject` without `--reason` exits 2 (usage) and changes nothing.
20. `fogon memory forget role:architect#<slug> --reason r` removes only that entry and commits with
    `Decision: forgotten`.
21. `fogon memory show <id>` prints a unified diff identical to the change `approve` then commits
    (`git show HEAD -- roles/` equivalent hunks).
22. Any write with uncommitted changes in a path it would touch refuses and changes nothing.
23. No git hook of the memory repo runs during any write (a test installs a `pre-commit` hook that writes a marker
    file; the marker never appears).

Server and startup:
24. `fogon-mcp serve` answers MCP `initialize` with server name `fogon-memory`, capability `tools`, and `tools/list`
    returns exactly the three tools of the contract with input schemas equal to the contract's (names, required,
    types, enums, patterns, limits).
25. `fogon-mcp serve` with a bad `--role`, `--agent` or `--memory` exits 2 with one stderr line and writes nothing to
    stdout.
26. The `fogon-mcp` process opens no listening socket (checked with the process's open file descriptors on Linux in
    the integration test, skipped elsewhere).
27. `fogon permissions install` with a `factory.yaml` that has one agent per role writes
    `<dir>/roles/<role>/mcp.json` with the absolute `fogon-mcp` path, `--role`, `--agent` and `--memory`; with two
    agents of one role it fails for that role with a message naming them; `fogon permissions check` reports a
    missing or changed `mcp.json`.

Quality: `make check` green (coverage at least 80% of lines, `missing_docs`, architecture rules: `fogon-markdown-memory`
depends only on `fogon-core` among workspace crates; `fogon-mcp` and `fogon-cli` wire it).

## Data model

No change to Fogón's SQLite state (ADR 0009 option A keeps proposals in the memory repo; the `memory_proposals` row
of `docs/DESIGN.md` is dropped if the human accepts it). Persistent data is the memory repo format above; the FTS5
index is per-process memory:

```sql
CREATE VIRTUAL TABLE items USING fts5(
  ref UNINDEXED, scope UNINDEXED, title, text,
  tokenize = 'porter unicode61 remove_diacritics 2'
);
-- recall: SELECT ref, scope, title, text, bm25(items, 0, 0, 5.0, 1.0) AS rank
--         FROM items WHERE items MATCH ?1 AND scope IN (...) ORDER BY rank LIMIT ?2
```

Statements are constants with bound parameters (`sqlx::query`), never formatted with input.

## Security (for the CISO's threat model)

Inputs:
- MCP tool arguments: written by the agent, which may be steered by prompt injection from issue text, code or web
  content. Untrusted. Bounded by the schema limits; the query never reaches FTS5 or SQL as syntax; text is stripped of
  control characters.
- Memory repo files and project `.fogon/` files: read as data and returned to agents. Approved memory is injected
  into every future agent's context of that role, so **a malicious entry is a persistent prompt injection**: the
  control is that nothing enters `MEMORY.md` without the human's approval, and `show` displays the exact text
  (control characters removed) before approve.
- Command-line flags of `serve`: written by `fogon permissions install` into the role dir, outside every role's
  write paths (ADR 0010).

Trust boundaries:
- Agent (Claude Code, tool calls) → `fogon-mcp` (same OS user, stdio). The server trusts its flags, not its input.
- `fogon-mcp` → memory repo (writes only `proposals/` and only through commits) and project dir (read-only, no
  symlinks, canonical path check).
- Human (`fogon memory`, run as the agents' user) → memory repo `roles/` (the only path that changes approved
  memory).
- Residual risk (ADR 0009 option A): the agent and the memory repo share the OS user. An agent with `git` in its
  allowlist (every role today) could in principle edit `~/.fogon/memory` through git subcommands that write the
  working tree (`git -C ... apply`, `checkout`). Mitigations to consider in design review: a guard rule that blocks
  any command naming the memory path, and `fogon memory` printing commits on `roles/` not made by `fogon memory`
  (`git log` without a `Decision:` trailer) as a warning. Decided by the CISO; listed so it is not missed.

Secrets: none. The server reads no token, opens no network connection and never calls the provider or GitHub.
Error messages never include environment values or file contents outside the memory being asked for.

Denial of service: pending proposals capped at 20 per role; inputs capped; project files over 256 KiB skipped; lock
wait capped at 10 seconds.

## How it will be tested

- **Unit (fogon-core)**: `MEMORY.md` parse/render round trips (fixtures from `brigade-memory` at `7954f8b`, entries
  with and without Source, comments, duplicate slugs), slug rule, change application (add/replace/remove), input
  validation of every use case with a fake `MemoryPort` (criteria 12, 13, 18 logic).
- **Adapter contract tests (fogon-markdown-memory)**: temporary git repos (`tempfile`, real `git`), covering recall
  ranking, diacritics, injection strings, project files rules, fingerprint rebuild, commits and trailers, locking
  across threads and processes, uncommitted-changes refusal, hooks never run, timing budget (criteria 1–11, 14–23).
- **Binary tests (fogon-mcp)**: spawn `fogon-mcp serve` and speak newline-delimited JSON-RPC with `serde_json`
  (`initialize`, `notifications/initialized`, `tools/list`, `tools/call`): contract schema comparison against
  `fogon-memory-mcp.yaml`, start-up failures, no listening socket (criteria 24–26), plus one end-to-end: propose
  through MCP, approve with `fogon memory`, recall through MCP.
- **Binary tests (fogon-cli)**: `fogon memory ...` output and exit codes against temporary repos; `permissions
  install/check` with `mcp.json` (criterion 27).
- **Emulator and demo (D48)**: in the recommended options the feature has no external integration (local git and
  local files only), so no new emulator is needed. Each pull request's "Demo" section shows real output: a
  JSON-RPC session piped into `fogon-mcp serve` against a fixture memory repo (`tools/list`, a recall, a propose) and
  the `fogon memory proposals/show/approve` output. If the human picks ADR 0009 option B, a GitHub emulator becomes a
  prerequisite sub-issue.

## Delivery plan (sub-issues, created after the ADRs are accepted)

Split by behavior; each part is mergeable and demoable on its own. Estimates are production code only.

| Stage | Part | Behavior | Size estimate |
| --- | --- | --- | --- |
| 1 | A | An agent recalls its role memory through `fogon-mcp serve` (core domain + parser + port + `MarkdownMemory::recall` with the FTS5 index + `rmcp` server with `memory_recall`, role scope) | about 700 lines |
| 2 | B | Recall also searches the project's `.fogon/` (project items, path rules, fingerprint over both) | about 250 lines |
| 2 | C | An agent proposes a memory change and lists pending ones (`memory_propose`, `memory_proposals`, git writer with lock) | about 500 lines |
| 3 | D | The human decides: `fogon memory proposals/show/approve/reject/forget` | about 600 lines |
| 3 | E | `fogon permissions install/check` writes and checks each role's `mcp.json` | about 200 lines |

B and C both build on A and touch different modules; D needs C's writer; E needs only A's `serve` flags. Part A is
the largest; it cannot be split further without leaving an MCP server with no tool or a tool with no server, neither
of which is a behavior.

## Rollout (the human's, not part of this feature)

After D and E merge, to switch the live brigade (needs the human, scope.md "Out of scope for the brigade"):

1. Clone `fogondev/brigade-memory` to `~/.fogon/memory` of the agents' user (no conversion: same format, zero
   entries today).
2. Re-run `fogon permissions install` (writes `mcp.json`); add `--mcp-config ~/.fogon/roles/<role>/mcp.json` to each
   agent's `custom_args` in Multica.
3. Change each `ROLE.md` "After the task" and the step instructions: call `memory_recall` at the start and
   `memory_propose` instead of opening a pull request to `brigade-memory`.
4. Decide what happens to the GitHub remote (keep as backup with manual `git push`, or archive).

The Architect will ask the Chief of Staff to open this as a human task when the parts merge.
