# Fogón

Fogón is an open source "software kitchen": a desktop app + CLI where a developer runs one AI agent per project
(loading skills such as security, architecture or QA when the task needs them) that turns product definitions into
reviewed pull requests.

The full design lives in `docs/DESIGN.md` (written in Spanish). It is the source of truth.
Read it before doing any work, and re-read the relevant section before each phase.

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

- Phase 0: validations (hours) of the external orchestrator the process started on (later replaced by the own orchestrator, see `docs/DESIGN.md`).
- Phase 1: the process by hand, no Fogón code. Role instructions with one Claude Code `settings.json` each, memory repo,
  CI templates, loaded manually into Andrew's orchestrator. Test project: fogon.dev (landing, waitlist API, devlog, deploy).
  (Harness v2 later replaced the roles with one agent per project and skills; see `docs/DESIGN.md`.)
- Phase 2: Fogón MVP. Rust core (`fogond`, CLI, MCP memory with rmcp), an orchestrator adapter, host runtime,
  basic Tauri 2 + React desktop app. From week 3 the project agent builds Fogón itself (dogfooding).
- Phase 3: measure for 2-3 weeks with the metrics in docs/DESIGN.md.
- Phase 4: v2 (workflow service that enforces gates, Graphiti memory backend, remote and Docker runtimes, chat gateway).
- Phase 5: own orchestrator inside `fogond` and polished desktop/mobile apps.

## UI work

- Before any change to `apps/desktop` or `packages/ui*`, read `design/ui-design.md`: the "Build a new screen"
  recipe and the component catalog. Build from `@fogon/ui`; a missing piece goes into `@fogon/ui` with a test and
  a gallery fixture, never into the screen.
- Look at the screen's captures (`apps/desktop/e2e/screens.spec.ts`) in both themes at 1440, 1100 and 820 px
  before calling it done. The design rules in `packages/design-rules` run with `pnpm -r test`.

## Environment

- Andrew's orchestrator server runs on his own machine (self-hosted, or local inside `fogond`). Ask for its URL and token when needed; never write them
  into files that go to git. Use `.env` (gitignored).
- Agent runtime for the pilot: Andrew's Mac mini, host runtime, with Claude Code logged in with his subscription.
- GitHub organization: `fogondev`. Domain: `fogon.dev`.

## Engineering rules

- Target repo layout is in the "Monorepo y onboarding" section of `docs/DESIGN.md` (Cargo workspace in `crates/`,
  desktop app in `apps/desktop/`, skills in `skills/`).
- Ports and adapters: nothing outside `fogon-orchestrator-client` talks to a remote orchestrator directly;
  everything else goes through the `fogon_core::work` and `ControlApi` ports.
- One branch per task, small PRs, tests for every behavior change. Run tests and linters before saying something
  is done.
- Never touch production systems or real user data. Never commit secrets.
- Ask before destructive operations (deleting files or branches, force pushes, dropping data).
