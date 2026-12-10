# Fogón

Fogón is an open source "software kitchen": a desktop app + CLI where a developer runs a brigade of AI agents
(Chief of Staff, Architect, Developer, DevOps, CISO) that turn product definitions into reviewed pull requests.

The full design lives in `docs/DESIGN.md` (written in Spanish). It is the source of truth.
Read it before doing any work, and re-read the relevant section before each phase.

## If you are a Fogón brigade agent

This file is for Andrew's own assistant. If you were started by Multica as a brigade role, your role instructions
and the workflow step take precedence over this file, questions go to the Chief of Staff (not to Andrew), and the
project rules for you are in `.fogon/scope.md`.

## How to work with Andrew

- Talk to Andrew in Spanish (Argentine Spanish is fine).
- Everything that is code, identifiers, file names, folder names, config keys, YAML/JSON values, examples and
  commit messages must be in English. Code comments may be in Spanish.
- Andrew is a senior backend developer and software architect. Be direct, skip basics, explain trade-offs.
- Before changing anything listed as a decision (D1, D2, ... in `docs/DESIGN.md`), stop and ask. Never change a
  decision silently.
- When a new decision is taken, append it to the decision table in `docs/DESIGN.md` with the next number (D31, D32, ...)
  and a one-line reason.

## Progress tracking

- `docs/PROGRESS.md` is the running checklist of phases and tasks. Update it as tasks start and finish.
- At the start of every session: read `docs/PROGRESS.md`, say in one or two lines where we are and what is next,
  then continue.
- Each phase has an exit criterion in the roadmap section of `docs/DESIGN.md`. Do not move to the next phase until
  the criterion is met and Andrew agrees.

## Phases (summary; details in docs/DESIGN.md)

- Phase 0: validations (hours). Multica API/CLI checks listed under "Mapeo del puerto Orchestrator a Multica".
- Phase 1: the process by hand, no Fogón code. Five `ROLE.md`, per-role Claude Code `settings.json`, memory repo,
  CI templates, loaded manually into Andrew's Multica. Test project: fogon.dev (landing, waitlist API, devlog, deploy).
- Phase 2: Fogón MVP. Rust core (`fogond`, CLI, MCP memory with rmcp), `MulticaAdapter`, host runtime,
  basic Tauri 2 + React desktop app. From week 3 the agent brigade builds Fogón itself (dogfooding).
- Phase 3: measure for 2-3 weeks with the metrics in docs/DESIGN.md.
- Phase 4: v2 (workflow service that enforces gates, Graphiti memory backend, remote and Docker runtimes, chat gateway).
- Phase 5: own orchestrator inside `fogond` (inspired by Multica) and polished desktop/mobile apps.

## UI work

- Before any change to `apps/desktop` or `packages/ui*`, read `design/ui-design.md`: the "Build a new screen"
  recipe and the component catalog. Build from `@fogon/ui`; a missing piece goes into `@fogon/ui` with a test and
  a gallery fixture, never into the screen.
- Look at the screen's captures (`apps/desktop/e2e/screens.spec.ts`) in both themes at 1440, 1100 and 820 px
  before calling it done. The design rules in `packages/design-rules` run with `pnpm -r test`.

## Environment

- Andrew's Multica runs on his own server (self-hosted). Ask for its URL and token when needed; never write them
  into files that go to git. Use `.env` (gitignored).
- Agent runtime for the pilot: Andrew's Mac mini, host runtime, with Claude Code logged in with his subscription.
- GitHub organization: `fogondev`. Domain: `fogon.dev`.

## Engineering rules

- Target repo layout is in the "Monorepo y onboarding" section of `docs/DESIGN.md` (Cargo workspace in `crates/`,
  desktop app in `apps/desktop/`, role packs in `roles/`).
- Ports and adapters: nothing outside `fogon-orchestrator` talks to Multica directly.
- One branch per task, small PRs, tests for every behavior change. Run tests and linters before saying something
  is done.
- Never touch production systems or real user data. Never commit secrets.
- Ask before destructive operations (deleting files or branches, force pushes, dropping data).
