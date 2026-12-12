# Progress

- [x] MVP cleanup (D115): the evals, the QA runner, the separate-user host mode, mutants, the history docs and the unused brand art are deleted; they stay in git history

## Phase 0: validations

- [x] Register fogon.dev
- [x] Create GitHub organization fogondev
- [x] Map the `Orchestrator` port against the previous external orchestrator's CLI/API (the Phase 0 results are in git history)
- [~] Check that the previous orchestrator's daemon respects per-agent Claude Code permissions (`settings.json`, D17): deny rules work, an allowlist needs a generated `PreToolUse` hook; agents inherit the host user's global Claude Code config (needs isolation)
- [x] Check that reassigning an issue to the next role's agent triggers it reliably (5/5)
- [x] Check that agents can read and write the `fogon_stage` metadata with the orchestrator's issue metadata command
- [x] Check that the orchestrator's agent-create instructions accept a full `ROLE.md` (128 KB)
- [x] Check that agents can comment and move statuses with the orchestrator's CLI from the Mac mini
- [x] Extra: the previous orchestrator's native workflows (custom statuses + handoffs) work as gates, approve and reject
- [x] Andrew: manual checks (UI rendering, token scope, per-role `CLAUDE_CONFIG_DIR` login)
- [x] Decide: native workflow vs `fogon_stage` metadata (D31: native)
- [x] Separate orchestrator account scoped to `fogondev` (token in `.env`)
- [x] D32: macOS user `fogon` running the orchestrator's daemon + one `CLAUDE_CONFIG_DIR` per role (isolation probe passed)
- [x] Start the `fogon` daemon at boot (LaunchDaemon); `~/developments` set to 700; `/etc/sudoers.d/pi-agent` removed
- [x] Clean up the `fogon-p0` sandbox

## Phase 1: the process by hand (fogon.dev as test project)

- [x] Write the 5 `ROLE.md` files (chief-of-staff, architect, developer, devops, ciso)
- [x] Write the per-role Claude Code `settings.json`: generated from each ROLE.md by `tools/roles/build.rb`, guard hook `tools/roles/guard.py`, installed with `tools/roles/install.sh` (end-to-end probe passed) (retired in FOGO-29; replaced by `fogon permissions install` and `fogon guard`)
- [x] Agent runtime for `fogon`: own Docker (Colima) and GitHub access (D37)
- [x] Create the role memory repo (one `MEMORY.md` per role + reflection/proposal instructions): `fogondev/project-memory`
- [x] Define the fogon.dev scope (pages, endpoints, data model, definition of done) (the scope document is in git history)
- [x] Create CI templates for the fogon.dev repo: security workflow (gitleaks, semgrep `p/default`, trivy); lint, tests and E2E added by DevOps in FOGO-14
- [x] Load agents into the previous orchestrator: 5 agents on the `fogon` runtime (Opus for Architect and CISO, Sonnet for the rest), workflow "Fogón brigade" (`templates/workflow/brigade.json`, `tools/workflow/render.py`), project `fogon.dev` with its repo
- [x] Run the first feature end to end: FOGO-14 "Waitlist signup", stack option B (Astro + Fastify, D39), one integration rejection, PR fogondev/fogon.dev#1 with CI green
- [x] Fix the process gaps found in FOGO-14: CoS resume did not start the asking agent, CoS marked the PR ready with CI pending, DevOps could not write `compose.yaml`, semgrep `--config auto` with `--metrics off` failed
- [x] Exit: one complete feature reaches `ready-for-human`: FOGO-14, reviewed and merged by Andrew (fogondev/fogon.dev#1, 2026-12-05)

## Phase 2: Fogón MVP

### Harness v2 (D98 to D112)

Fogón moves from a role brigade with gates to a lean harness: the project is the unit, one main agent per chat session, per-project memory, roles as on-demand skills, verification at the end (article: https://claude.dev/blog/unhobbling-agent-harnesses/). Plan and specs: `odd/tasks/harness-v2.md`; one branch and PR per stage against `feat/harness-v2`.

- [x] E0: `docs/DESIGN.md` describes the new model and why we changed (D98 to D105, replaced decisions marked), PROGRESS, the desktop v1 plan closed (#258)
- [x] E1: memory per project (Brasa `space=<project>`); `fogon-mcp` takes the project instead of the role (#259)
- [x] E2: `roles/*/ROLE.md` become `skills/<name>/SKILL.md` (security, architecture, infra, frontend, backend, qa); `SkillPack` replaces `BrigadePack` (#260)
- [x] E3: one agent per project: `agent_profiles`/`agent_profile`/`done_criteria` in `factory.yaml`/`project.yaml`, the base prompt, SQLite (`agents.project`) and the orchestrator sync, the install per project agent, the chat to the project's agent, the bridge bound to the project (D107) (#261)
- [x] E4: delete workflow, gates, handoff, transitions, routing, the ci-gate agent, per-role permissions, `/brigade` and `/line`, per-role evals cases, the experiments flow. E4a (the role screens and their fogond API) in #262 (D108)
- [x] E4b: `Role`, `BrigadePack`, `roles/`, the per-role eval cases and records, `templates/workflow/`, `tools/workflow/`, the experiments flow and `.fogon/reviews/` deleted; `.fogon/project.yaml` takes the one-agent shape (#263)
- [x] E5: `fogon check`, the final deterministic check, shown on The Pass (#264)
- [x] E6: turn meter with real limits and the `report_problem` MCP tool (#265)
- [x] E7: desktop: opening a chat means picking a project (several chats per project); perspectives row from skill loads; Activity per project; Chief of Staff leftovers removed (#266)
- [x] E8: harness profiles `lean`/`guided` per agent profile (default by provider and model, D111); evals per task instead of per role: three cases, `fogon eval run --profile`, `fogon eval compare` (D112) (#267)
- [x] E9: final sweep (no role agents or mandatory delegation left in code, config or docs: what remains is history, review-finding labels and skill or perspective names), README, DESIGN and PROGRESS brought up to date, desktop captures reviewed, full suites green. Next: an independent verification of the whole feature and the PR to `develop`
- [x] Closed 2026-12-11: D6, D46, D50, D65, D68, D72, D82 and D83 marked (#270); `card` left the ruleset; the role wording in `.gitignore`, `pnpm-workspace.yaml` and the runtime script fixed (#269). Open for Andrew: D51 (business model) still names roles and gates.

### Exit from the external orchestrator (D116)

Fogón gets its own orchestrator (control plane) and runtimes (execution plane, outbound connections), local or deployed, and the previous external orchestrator is removed. Design: `docs/DESIGN.md`, "Orquestador y runtimes" (D116 to D131); one branch and PR per stage against the exit branch.

- [x] R0: design: decisions D116 to D131, the section "Orquestador y runtimes" and the stage plan
- [x] R1: domain and store: tickets, messages, runs, run events, queue, leases (`fogon-core::work`, `WorkStore`, SQLite), `fogon-app`, `make arch` rules
- [x] R2: runtime and local mode: `RunExecutor`, `Launcher` (host, sbx), Claude Code `ProviderDriver`, in-process link (`LocalLink`), `fogon-launcher` (absorbed `fogon-sandbox`), `fogon-app::build_local`; end-to-end with the provider emulator; a real `sbx` turn in the project's sandbox
- [x] R3: HTTP API and remote runtime: `orchestrator.yaml`, server and client crates, tokens, `fogon orchestrator serve`, `fogon runtime serve` (contract, auth, server, client, `build_orchestrator_server`; part 2: the CLI commands and the cross-process e2e, `crates/fogon-cli/tests/orchestrator_remote.rs`)
- [x] R4: own prompt (`HarnessPromptSource`), agent tools (`get_ticket`, `deliver_result`, `report_problem`, `link_pr` + memory) in `fogon-mcp` through the runtime gateway (`fogon-launcher::gateway`, per-run secret), memory on the orchestrator (`fogon-brasa`), guard and turn meter without the previous orchestrator's CLI, token limit cut at 120%, host launcher refuses a real provider with bypassed permissions (`crates/fogon-app/tests/agent_tools.rs`, ignored real probe `sbx_real.rs`)
- [x] R5: `fogond` and the desktop on the orchestrator: `ControlApi` port with in-process and HTTP adapters, chat as the ticket thread, Pass, activity, approvals, problems, stats, `fireTicket`, push events instead of the collector (contract 2.1.0; the e2e kitchen runs a real orchestrator). Sync, doctor and setup still read the previous orchestrator until R6
- [x] R6: config and onboarding without the previous orchestrator: `orchestrator:` block in `factory.yaml` (D134), `fogon init`, `login`, `doctor` (sandbox per project, claude in the sandbox, gateway rule), `fogon sync` as apply the configuration, projects store repos, model, effort, token limit and the rendered prompt (migration 22, D133), production wiring of local mode with a sandbox per project and a per-run gateway (D132)
- [x] R7: deploy: orchestrator image and compose (`deploy/`), `docker` launcher (`fogon-launcher::docker`, `fogon runtime serve --launcher docker`), `deploy/smoke-local.sh` (docker and host launchers against the compose orchestrator), topology docs (`docs/usage/deploy.md`), Linux gateway bind (D135). Open for Andrew: deploy to the real server, and a headless runtime token (D129 keeps it in the keychain)
- [x] R8: removal: the previous orchestrator's adapter and emulators, contracts, environment variables, guard rules and docs; no reference left in the tree
- [x] R9: live cutover on the Mac, smoke chat to PR, previous orchestrator's local daemon stopped (2026-12-11: FOGO2-2 opened fogondev/fogon.dev#6 from a sandbox run; workspaces moved out of `~/.fogon`, D136)

> **Superseded by D98 (harness v2):** the brigade described below (roles, gates, presets, brigade evals) is replaced by one agent per project session; the notes stay as history.
>
> **Refocus (2026-12-10, D91, D92):** until v1, Fogón is built by Claude Code in a loop against `odd/tasks/desktop-v1.md`, not by the brigade. The v1 brigade is Chief of Staff, Developer and QA; the Architect comes back in v2. Evals and experiments are frozen.

> **Brasa first (D62–D65, ADR-001, the context layer), pause lifted on 2026-12-07:** steps 0–3 work and the brigade gets its context pack every turn, so Fogón work resumes: #65 (FOGO-89) and #66 (FOGO-85) first, then the `fogond` server (FOGO-88) and the desktop app. Brasa steps 4–6 continue alongside.
>
> **Host rollout (2026-12-07):** the host rollout script and the separate-user runtime were deleted in the MVP cleanup (D115). Requirement for `fogond`: after an upgrade it installs its binaries and refreshes every role's hooks and MCP config itself, with no manual step.
>
> - [x] Step 0: run-start channel verified: `CLAUDE.md` in the role's `CLAUDE_CONFIG_DIR` reaches the model whole; MCP `initialize` instructions are cut between 4 and 6 KB; the task pack goes through a tool (FOGO-114)
> - [x] Step 1: `brasa-core` and `brasa-sqlite` (FOGO-115, PRs #68 and #69, CISO approved in round 3)
> - [x] Step 2: `brasa-mcp`, `brasa-cli`, `fogon-brasa` (evidence from gates, CI, QA, merges), migration of the 14 entries and 26 proposals, `fogon-markdown-memory` retired
>   - [x] `brasa-mcp`, `brasa-cli`, `fogon-brasa`, taint rules D67 (PRs #70 to #76)
>   - [x] Migration: 7 legacy entries exported for import, 2 CISO lessons moved to `roles/ciso/ROLE.md` (#74); the 26 proposals stay in the old repo (Andrew's choice)
>   - [x] OS sandbox for every role (D68, #77), project settings unwritable (D69, #79), serde_json advisory (#78)
>   - [x] Composition: `fogon-mcp` serves Brasa, roles use its tools, `fogon memory` wraps `brasa-cli`, `fogon-markdown-memory` retired (stacked on #79)
>   - [x] Rollout (Andrew, 2026-12-07): `colima stop` and restart the runtime, `fogon permissions install`, load each `mcp.json` into the agent's `mcp_config`, `fogon memory import` of the 7 entries
> - [x] D70: Fogón clones each project's home repo before every turn (`fogon prepare-run` hook, CISO N1/P1); rollout: install `fogon`, `fogon sync`, `fogon permissions install`; prune the old repo-checkout worktrees (CISO P2) and move aside the old checkout in the run directories of active issues, which the hook skips (CISO Q2) (rollout done 2026-12-07)
> - [x] Step 3: context packs in every run, budgets per role: the first live run after the rollout (FOGO-123) called no memory tool, so the turn hook now pushes the pack (`fogon-mcp pack`, outside the sandbox, like D70's clone), 4 k (Chief of Staff, DevOps) to 12 k (Architect); rollout: build and install `fogon-mcp`, `fogon permissions install`, reload each `mcp.json` into the agent; then check a live run (verified live 2026-12-07)
> - [ ] Step 4: spec slices per part
> - [ ] Step 5: shadow mode, 2 weeks in the background, then human approval off
> - [ ] Step 6: docs (`crates/brasa/README.md`, `docs/brasa/`) and a standalone usage example

- [x] Revisit D38: `fogondev/fogon` public with rulesets, bot account `fogondev-agent` (D40)
- [x] Rust workspace skeleton: `fogon-core` by contexts, adapter and entry point crates (D41, D42), license (D43), quality gates and CI (D44)
- [x] Make the CI jobs required status checks: ruleset `required-checks` on `master` and `develop` (lint, test, coverage, deny, architecture, gitleaks, semgrep, trivy)
- [x] Brigade setup for this repo: `cargo` in the agent policy, quality gate files owned by DevOps, `.fogon/scope.md`, a project `fogon` in the orchestrator with its own workflow; every step reads `.fogon/scope.md` first
- [x] D45: the Chief of Staff talks to the human in their language and explains every decision
- [x] Process follow-ups from FOGO-15: a workflow path for infrastructure sub-issues (today they are closed by hand); the Architect checks the exact dependency tree (`cargo tree`) before presenting options
- [x] `fogon doctor` against the previous orchestrator (REST): FOGO-15, built by the brigade (PR #2)
- [x] `factory.yaml` parsing: FOGO-17 (`serde-saphyr`, ADR 0003), license exception in FOGO-18 through the new infrastructure path
- [x] State in SQLite with migrations (`fogon-sqlite`) (FOGO-19 PR #6, hardening FOGO-21 PR #7)
- [x] `fogon sync` (FOGO-22: FOGO-23 PR #8, FOGO-24 PR #9, FOGO-25 PR #10); the hand-made brigade of project fogon taken over on 2026-12-06
- [x] Orchestrator emulator: a standalone stateful emulator agents run end to end, plus a "Demo" section with real CLI output in every PR (D48): FOGO-31 (PRs #20, #22, #24); serves contract 1.2.1 since FOGO-45 (PR #26). Open: the roles' policies cannot run `examples/demo.sh`, so the human runs it (a `make demo` target is a policy decision)
- [x] QA role (D53, FOGO-74): `ROLE.md`, permissions, a `qa` gate after integration in the workflow, tests on the real target environment (macOS, agent user) and against the emulators; deployed with `fogon sync`. Part A1 (`fogon qa run` validation) merged (PR #52); A2 execution merged (PR #55, interrupted runs swept at start); B merged (PR #57: real terminal, Ctrl-C, git fixtures, `--base` diff, first scenarios), C turned the role on (FOGO-77, PR #58, with the guard rules of FOGO-86, PR #59); live since 2026-12-07: the `qa` agent exists and the workflow is integration → qa → security_review. Since D77 QA is QA automation (a specialist invoked by `test_suite` tasks), not a gate
- [-] Superseded by D98 and D102 (`fogon check`, E5): deterministic CI gate (D76) and QA as a specialist (D77), FOGO-143: the `ci-gate` hook decides `integration` (A1 FOGO-144, failure details A2 FOGO-146, criteria mapping A3 FOGO-149), DevOps's `infra` entry (C FOGO-145) and QA's `test_suite` entry (D FOGO-148) merged; part B (FOGO-147) is the one workflow migration: the `ci-gate` role and agent, `integration_gate` and `base_branch` in `factory.yaml`, the `qa` step leaves, install writes the hook settings; the rollout and the live check (AC33) are Andrew's
- [x] Brigade metrics into the Fogón state: `fogon stats` with time per gate, rejections, PR size, tokens and cost per run by provider and model (FOGO-41, PRs #25 and #26); a run against the real orchestrator is pending
- [x] Host runtime (`fogon-host-runtime`), with a scripted provider emulator (D48) and `fogon doctor --host`: FOGO-54 (PRs #31, #32, #33)
- [-] Superseded by D98 (evals per task, E8): brigade evals (D48, ADR 0011): parts A-D merged (`fogon eval check`, `grade`, `compare`, `replay`; PRs #34, #35, #36, #38); part E (real runs in a container, D55, ADR 0014): E2 container image and `fogon eval setup` merged (PR #50); E3 core merged; E3b-1 hardening merged (PR #54), E3b-2 provider and workspace in progress (FOGO-83), then E3b-3 `fogon eval run` (FOGO-84); part F (prose graded by Sonnet 5.5) after E
- [x] Role permissions from Rust (`fogon-claude-code`, replaces `tools/roles/`): FOGO-26; guard (PR #11), install and check (PR #12) and attribution (PR #13, D49) merged; Rust guard rolled out to the brigade on 2026-12-06; FOGO-33 is the rollout test run; `tools/roles/` retired (FOGO-29)
- [x] Memory MCP server (D54: `rmcp`, SQLite FTS5, local git repo): FOGO-58, PRs #39, #44, #45, #47, #48, #49. Live since 2026-12-06: delivered through the orchestrator's `mcp_config` (ADR 0010 amended), guard allow-list for its CLI (FOGO-79, PR #51); first 9 proposals approved. Next: FOGO-78 (memory in the prompt, expiry, size cap)
- [x] `fogon init` and `fogon login`: keychain `login`/`logout` (PR #27), `init` with machine choice (PR #40), agent CLI detection and projects (PR #46). All checked in a real pty
- [~] `fogond` local API (D47, D57-D59): design merged (PR #61: spec, ADR 0015, OpenAPI contract with 35 paths, CoS chat with cards, SSE with replay); 21 sub-issues FOGO-88..FOGO-107, starting with FOGO-88 (the server): what the desktop app needs (factory state, issues and runs, gates, stats, memory proposals); today `fogon-daemon` is a stub
- [ ] Basic Tauri 2 + React desktop app on top of `fogond` (the three-role brigade part is superseded by D98; see E7): plan and status in `odd/tasks/desktop-v1.md` (D91, D92)
- [ ] Distribution without Apple notarization (D56): GitHub releases for macOS (arm64, x64) and Linux, Homebrew tap `fogondev/tap` for the CLI, ad hoc signed `.dmg` for the app with the "Open Anyway" step documented, Tauri updater key
- [ ] Onboarding documentation, written last against the real install and app, and checked by someone following it from scratch
- [ ] Before opening to people Andrew does not know: Apple Developer account (99 USD/year), signed and notarized app (D56)
- [ ] Exit: someone else sets Fogón up from scratch with the documented onboarding

## Agents platform (D138 to D147)

N user-defined agents per workspace, run isolated and verified. Plan, specs and tasks: `odd/tasks/agents-platform.md`. Secrets use the `age` crate (H1, D39). Delivery: integration branch `feat/agents-platform`, one PR to `develop` per phase.

- [ ] P0 Ground: hide Codex, `sbx` found from the app, provider conformance suite
- [ ] P1 Workspaces and access
- [ ] P2 Agents as entities, orchestrator as the source of truth
- [ ] P3 Isolation per agent: sandboxes, secrets, MCP servers, egress
- [ ] P4 Guardrails
- [ ] P5 Talk and work
- [ ] P6 Memory per agent and per project
- [ ] P7 Workspace tickets and handoff
- [ ] P8 Triggers

## Phase 3: measure

- [-] Superseded by D98 (metrics per task, E8). Frozen until v1 (D92). Self-measurement (D85, 2026-12-09): every brigade change is an experiment measured against what we have. Stage 0 in progress: the flow and card template (`docs/experiments/`), the guard lists, the CI check, more eval cases, and real-use monitoring by recipe. The brigade is paused (no new issue promoted) until stage 0 is done.

## After the MVP

- [ ] Second provider adapter (Codex or OpenCode) with its permissions and usage metrics, before charging for anything (D51)
- [ ] Paid team features: audit trail of gate decisions, shared memory, SSO, policy packs, multi-developer metrics (D51)
- [ ] Fogón Cloud: hosted orchestrator and runtimes, the user brings their own API keys (D51)
- [-] Superseded by D98 and D104 (agent and harness profiles): brigade presets to choose in `fogon init` and onboarding: solo, standard, secure (D52)
- [-] Superseded by D98 and D104 (agent profiles per project): custom brigades in `factory.yaml` (add or remove roles and gates, provider and model per role) with `fogon brigade check`, also run before `sync --apply` (D52)
- [-] Superseded by D98 and D99 (community skill packs may follow): community brigade packs, certified by evals (D48, D52)
- [ ] Open data telemetry (D50): anonymous summary to a Fogón collector, public page fogon.dev/data with CSV/JSON, `fogon telemetry disable`, `FOGON_TELEMETRY=0`, `DO_NOT_TRACK=1`, off in CI
