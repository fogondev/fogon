# FOGO-153 QA report

- Head: 902744a (pull request #134; last code commit 7e82f2a) · Base: develop bf92b03
- Environment: macOS (Darwin 25.2.0), agents' user; `fogon qa run` not used (see below)
- Budget: 0 exploratory scenarios, 0 min

## Acceptance criteria

| AC | Result | Evidence |
| --- | --- | --- |
| AC2d (guide sections, Rakazo header + Apache-2.0 + changes list, rules named with rationale, NOTICE) | PASS (CI) | Read `design/ui-design.md` (all 8 sections, header with commit 3f3965c, 7 changes, 6-row rule table with rationale) and `NOTICE`; `guide.test.ts` checks both; `web-test` pass, run 48166610363 (on 7e82f2a) |
| AC2e (rules 1-6, fixture that fails, message names fix) | PASS (CI) | six `rules/*.test.ts` with fixtures; `web-test`, `web-lint`, run 48166610363 |
| AC2f (bundle check after build, 350 KB budget, prints largest files, fixture dist unit test) | PASS (CI) | `bundle-size.budget.json` = 350; `bundle-size.test.ts` + `fixture-dist`; `web-bundle`, run 48166610363 |

The head commit 902744a only adds the integration report; CI on it (runs 48167563662/693/710) was still in progress when I finished. The same checks passed on 7e82f2a (runs 48166610673, 48166610363, 48166610350).

## Before and after
No CLI command changed. This part is docs plus a TypeScript test package; there is no scenario to run with `fogon qa run`, and no `qa/scenarios/**` or `qa/seeds/**` change.

## Reproduced bugs
None named.

## Exploratory
Not run: nothing user-runnable. `stack_commands: false` for QA, so I did not run pnpm locally; behavior evidence is CI.

## Repository hygiene
Added files: guide, NOTICE, `packages/design-rules/**` (including `src/fixture-dist/**`, an intentional test fixture), `pnpm-lock.yaml` (9 lines), the integration report. No generated or binary artifacts.

## Findings
### F1 (minor): copyright holder wording not verified against Rakazo's LICENSE
The header says "Copyright Rakazo contributors". I have no network, so I could not compare with Rakazo's LICENSE (DevOps's open point). The human should confirm at The Pass.
