# ADR 0009: Where the memory repo lives, how it is committed, and how proposals are approved

Status: accepted (2026-12-06, by the human on FOGO-58: "A on all four"; recorded as D54 in `docs/DESIGN.md`)
Date: 2026-12-06
Issue: FOGO-58
Deciders: the human (D39). The Architect recommends; the Chief of Staff presents the options.

## Context

D10 and D13: role memory is markdown in git, shared by every agent of the role, with the contributing agent and task
recorded, and nothing is learned without the human's approval. Today this is done by hand in `fogondev/brigade-memory`
(private GitHub repo): one `roles/<role>/MEMORY.md` per role, and an agent proposes a lesson by opening a pull request
that the human merges or closes. FOGO-58 replaces the hand-made part with `MemoryPort` (`propose`, `approve`,
`reject`, `forget`) so agents stop editing memory files.

`docs/DESIGN.md` leaves open "¿El repo de memoria de roles es uno por usuario o uno por workspace?". This ADR answers
it for the MVP together with three linked questions, because the answer to one fixes the others:

1. Where the memory repo lives.
2. Who commits, and where pending proposals are stored.
3. Where the human approves or rejects.
4. How the content of `fogondev/brigade-memory` is migrated.

Facts that constrain the answer:

- Agents run as the macOS user `fogon` (D32); the MCP server is a child of the agent's provider CLI, so it runs as
  that user too. The human already runs `fogon permissions install` and `fogon sync` for that user.
- The agent role policies allow no network (`network: false`) for most roles, and the MCP server must work for all of
  them.
- D48: every external integration needs a stateful emulator for end-to-end tests. Fogón has emulators for Multica and
  for the provider CLI, but **none for GitHub**.
- As of 2026-12-06, `fogondev/brigade-memory` has one commit (`7954f8b`), four `MEMORY.md` files with **zero entries**
  (only the header and the entry-format comment) and no pull requests, open or closed.

## Options considered

### Option A (recommended): a local git repo on the agents' machine; proposals and decisions are local commits; the human decides with `fogon memory`

- **Location:** one memory repo per Fogón installation (per agents' user), default `~/.fogon/memory` of that user
  (machine-level config, D28), overridable with `--memory` or `FOGON_MEMORY_PATH`. It is a normal git working copy:
  the human may give it a remote (for example `fogondev/brigade-memory`) and push it for backup or sharing, but Fogón
  never fetches or pushes.
- **Layout:** today's format, unchanged: `roles/<role>/MEMORY.md` with the entry format already documented in each
  file (`## <title>`, one to three lines, `Source: <agent>, <project>/<issue>, <date>`). Fogón adds
  `proposals/<id>.json`, one file per pending proposal.
- **Commits:** every write is one local commit by Fogón with structured trailers (`Proposal:`, `Proposed-by:`,
  `Task:`, `Decision:`, `Reason:`), so `git log` is the audit trail: proposed, approved, rejected (with reason) and
  forgotten entries all stay in history. Writers take an exclusive file lock (`.git/fogon-memory.lock`) so two agents
  proposing at once, or an agent proposing while the human approves, never interleave. Git runs as the `git` CLI
  (already required on every host), with repository hooks disabled.
- **Approval:** the human runs `fogon memory proposals`, `show <id>`, `approve <id>`, `reject <id> --reason ...` and
  `forget <ref> --reason ...` as the agents' user (like `fogon permissions install`). Agents can propose and list
  pending proposals through MCP, never decide. The desktop app's decision inbox can call the same use cases later.
- **Migration:** none needed: the format is today's. The human clones `fogondev/brigade-memory` to `~/.fogon/memory`
  when rolling the server out to the brigade (a separate step that needs the human, see the spec's rollout section).

Pros: no network and no GitHub token in the MCP server; fully testable with temporary git repos (no emulator
needed); approval inside Fogón, where the future app will show it; the audit trail is plain git.
Cons: the human approves from a terminal until the app exists, instead of GitHub's pull-request UI; sharing memory
between machines is a manual `git push`/`pull` (acceptable for the MVP: one runtime host, D29); the memory repo and
the agents share one OS user, so the barrier against an agent editing approved memory directly is the role guard
(write paths and command allowlist), not the operating system (see the spec's security section).

### Option B: proposals as GitHub pull requests to a remote memory repo (today's process, automated)

The MCP server keeps a clone of the remote, and `propose` pushes a branch and opens a pull request with `gh`;
approving is merging on GitHub; `recall` fetches before reading.

Pros: the human keeps GitHub's review UI and notifications; the remote is always the source of truth, so several
machines share memory for free.
Cons: the MCP server needs network and a GitHub token able to push and open pull requests, for every role, including
those whose policy has `network: false`; recall depends on GitHub being reachable; D48 requires a GitHub emulator,
which does not exist yet (a new sub-feature of its own); approval happens outside Fogón, so Fogón must poll GitHub to
learn the decision; agents' pull requests to a repo they can push to blur who approved (D40 needed a bot account and
rulesets for the code repo).

### Option C: proposals in Fogón's SQLite state, markdown written only on approval

Pending proposals go to the `memory_proposals` table that `docs/DESIGN.md` lists in the state; `approve` writes the
entry to the markdown repo and commits.

Pros: proposals are queryable rows; the app can list them without reading a repo.
Cons: two stores for one concept (a proposal in SQLite, its result in git), so the audit trail is split; the MCP
server, which runs inside the agent's process tree, writes Fogón's state database, against the design rule that
runtimes never touch the state directly (it breaks when runtimes become remote); rejected proposals leave no trace in
the memory repo.

## Decision

**Option A**, chosen by the human: a local git repo (`~/.fogon/memory` of the agents' user, today's format),
proposals and decisions as local commits with trailers, decisions through `fogon memory approve/reject/forget`,
migration by cloning `fogondev/brigade-memory`. It needs no network, no new credentials and no new emulator, and
gives a complete audit trail in git. Its main cost (approving from a terminal) is temporary: the app's decision inbox
will call the same use cases.

This answers the design's open question as "one memory repo per Fogón installation, `~/.fogon/memory` of the agents'
user". The `memory_proposals` row of the state table in `docs/DESIGN.md` is no longer needed (the human updates it
when convenient; this feature does not create that table).

## Consequences

- A: no new dependency. `fogon-markdown-memory` shells out to `git` with `std::process`. Fogón never pushes; the human
  owns the remote. Rollout (cloning, `ROLE.md` changes, MCP registration) is a human step.
- B: a GitHub emulator becomes a prerequisite (D48), the MCP server needs network and a token for every role, and
  role policies change.
- C: a migration in `fogon-sqlite`, a state write path from the agent side, and a later rework when runtimes go
  remote.
