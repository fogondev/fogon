# Progress

## Phase 0: validations

- [x] Register fogon.dev
- [x] Create GitHub organization fogondev
- [ ] Map the `Orchestrator` port against Multica's CLI/API (table in docs/DESIGN.md, verify on Andrew's Multica)
- [ ] Check that the Multica daemon respects per-agent Claude Code permissions (`settings.json`, D17)
- [ ] Check that reassigning an issue to the next role's agent triggers it reliably
- [ ] Check that agents can read and write the `fogon_stage` metadata with `multica issue metadata`
- [ ] Check that `multica agent create --instructions` accepts a full `ROLE.md`
- [ ] Check that agents can comment and move statuses with the Multica CLI from the Mac mini

## Phase 1: the process by hand (fogon.dev as test project)

- [ ] Write the 5 `ROLE.md` files (chief-of-staff, architect, developer, devops, ciso)
- [ ] Write the per-role Claude Code `settings.json`
- [ ] Create the role memory repo (one `MEMORY.md` per role + reflection/proposal instructions)
- [ ] Define the fogon.dev scope (pages, endpoints, data model, definition of done)
- [ ] Create CI templates for the fogon.dev repo (lint, tests, E2E, semgrep, gitleaks)
- [ ] Load agents into Multica and run the first feature end to end
- [ ] Exit: one complete feature reaches `ready-for-human`

## Phase 2: Fogón MVP

- [ ] Not started

## Phase 3: measure

- [ ] Not started
