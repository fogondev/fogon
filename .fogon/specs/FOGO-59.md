# FOGO-59: Brigade evals — cases graded by effects and a versioned rubric (D48)

Status: draft, waiting for the human's decisions in ADR 0006 (`proposed`): when real provider runs happen and with
what budget, and whether a model grades the prose. Sub-issues are created once ADR 0006 is accepted.
Contracts: none. No HTTP endpoint is added or changed. The case, rubric and run record files are local file formats,
specified in this spec (section "File formats").
Depends on: FOGO-31 (Multica emulator conventions), FOGO-41/45 (metrics domain: `UsageLine`, `TokenCounts`, `Cost`,
`PriceTable`), FOGO-54/56 (provider emulator), FOGO-29/26 (role permissions install and `fogon guard`).
New production dependencies: **none**. Everything below uses crates already in `[workspace.dependencies]` (`serde`,
`serde_json`, `serde-saphyr` inside `fogon-yaml` only, `clap`, `thiserror`, `tempfile`) and `std::process` for `git`
and the provider CLI. The only ADR is 0006, for the spending and grader decisions.
Quality gate changes: none.

## Problem

D48 says a change to the brigade (a `ROLE.md`, or the workflow's step instructions) is measured before it is synced,
not assumed. Today nothing measures it: the only signal is the live brigade working on real issues, after the change
is already in production. D52 also needs a pass/fail bar to certify a brigade. We need:

1. A set of **cases**: a fixture repository plus an issue in a given status for a given role, and the **effects** that
   role's turn must produce (status transition, verdict, files on the branch, pull request, comments, metadata), plus
   the cost of producing them (tokens, time).
2. A **versioned rubric** for the prose the brigade writes (handoffs, verdicts, questions, notes to the human).
3. A way to run the cases against a candidate brigade, grade them, and compare the result with a baseline.

The hard constraint: a real run of a role spends the human's provider subscription. So the design separates what is
free and deterministic (and can run in CI on every pull request) from what spends tokens (and only runs when the human
decides, under ADR 0006).

## What runs where (the central split)

| Tier | What it checks | Tokens | Where it runs |
| --- | --- | --- | --- |
| **T0. Static** | Cases, fixtures and rubric are valid and coherent (`fogon eval check`). | none | `make check` (through `fogon-cli` tests), every PR |
| **T1. Grader goldens** | The effect grader and the deterministic rubric checks give the expected grade on committed run records (hand-made, and copied from real brigade comments). Catches a grader or rubric change that silently changes grades. | none | `make check`, every PR |
| **T2. Scripted replay** | The whole runner end to end: case materialized, the provider emulator plays a **scripted agent** that calls the `multica` and `gh` stand-ins and `git`, effects collected, graded. Proves the harness, not the model. | none | `make check`, every PR |
| **T3. Real runs** | The candidate brigade's real behavior: the real provider CLI runs a role on a case. The only tier that says whether a `ROLE.md` or workflow change is better or worse. | **yes** | Only as ADR 0006 decides (trigger, frequency, budget). Never in CI by default, never by a brigade agent. |
| **T4. Model-graded prose** | Rubric criteria a deterministic check cannot judge (clarity for a non-technical human, actionable findings). | **yes (small)** | Only if ADR 0006 approves it, with the model it names; only on T3 records. |

Honest limit: T0–T2 cannot tell whether a `ROLE.md` change makes the brigade better. They keep the measuring
instrument correct and cheap; only T3 (and T4) measure the brigade. The deterministic rubric checks (T1) do apply to
T3 records at no extra token cost.

## Scope

- Core context `evals` in `fogon-core` (domain and use cases, no I/O): cases, expectations, run records, effect
  grading, rubric and its deterministic checks, comparison of two sets of records, and the "run a case" use case
  through ports.
- `fogon-yaml`: parse case and rubric YAML into the core types (the only crate that uses `serde-saphyr`, ADR 0003).
- New adapter crate `fogon-evals`: the evals directory layout, run records (JSON) read and write, materializing a
  case into a temporary run directory (git repository with a local bare `origin`, stand-in state, environment
  allowlist), collecting effects after the run, secret redaction.
- New dev-tool crate `fogon-agent-cli-emulator` (`publish = false`, never a normal dependency): stand-ins for the
  agent-facing `multica` and `gh` CLIs, backed by a JSON state file. A multi-call binary, like the provider emulator.
- `fogon-provider-emulator`: script version 2 adds an optional `exec` list to a rule, so a scripted agent can produce
  effects (T2).
- `fogon-claude-code`: the agent-run adapter (invoke `claude -p` for one role turn with the role's installed
  permissions, parse its JSON result into usage, turns and duration) and, if ADR 0006 approves T4, the prose-grader
  adapter.
- `fogon-cli`: `fogon eval check | grade | compare | run`.
- The suite itself, under `evals/` at the repository root: one fixture repository, six cases, rubric v1, the harness
  brief, and committed records with their expected grades.

## Non-goals

- No change to the live brigade: `roles/`, `templates/workflow/`, `tools/`, the brigade's Multica workspace and its
  memory repo are read, never written. The runner reads a candidate role pack and workflow template from paths the
  user gives.
- No multi-step chains (a case is one role's turn). Chains (CoS → Architect → CISO → ...) are a later case kind; the
  record format leaves room for them (`turns` is a list).
- No brigade presets, community packs or certification (D52), and no `fogon brigade check` validator (D52, separate).
- No emulation of the real Multica agent API, and no use of the real `multica`/`gh` CLIs during an eval (decision 2).
- No GitHub emulator for PR reviews, checks or merges: the `gh` stand-in records PR creation and edits only.
- No scheduled or CI real runs unless ADR 0006 chooses that option; even then, its automation is a follow-up issue.
- No statistics beyond counts and medians (no significance tests). Repetitions (`--repeat k`) give the spread.

## Decisions taken in this spec (reversible, no new technology)

### 1. A case is one role's turn on one issue, graded by effects

A case fixes the world before the turn (fixture repository and branch state, the issue with its status, description,
comments and metadata) and the role that handles it, then states the effects that must hold after the turn. Effects
are facts the runner observes, never the agent's own claims: the final status and the transition taken, comments
posted (parsed headers), metadata written, sub-issues created, files changed on each pushed branch (from `git` in the
bare `origin`), PRs recorded by the `gh` stand-in, commands the stand-ins refused, plus tokens, turns and wall time.

### 2. The agent talks to stand-ins of `multica` and `gh`, not to emulated servers

Agents use the `multica` CLI (through `MULTICA_CLI_PATH`) and `gh`. Emulating the HTTP API behind the real `multica`
CLI would mean reverse-engineering an undocumented API and giving the real CLI a login; the stand-ins are smaller,
fully hermetic and record every call. The cost: the stand-in implements a subset of the CLI (listed in "Agent CLI
emulator"), and an unknown subcommand is recorded as `unsupported` and fails with exit 97, so a role that relies on
a missing command shows up in the record instead of passing silently.

### 3. The runner writes its own brief, versioned in the suite

Multica's daemon composes the agent's brief (agent identity, platform instructions, per-turn message). The runner
composes the equivalent from `evals/harness/brief.md` (versioned, `brief_version` in each record): the role's
`ROLE.md` body as the agent identity, the stand-in commands, and the per-turn message with the `[Project workflow]`
block rendered from the candidate workflow template (preamble plus the step's instructions, same placeholders as
`tools/workflow/render.py`). Trade-off: an eval measures the role under our brief, not under Multica's exact text. It
is the price of not depending on Multica's internals; when Multica's brief changes in a way that matters, the harness
brief is updated in a reviewed PR and the version bumps, which invalidates comparisons across versions (decision 7).

### 4. Real runs reuse production permissions and the guard

For each run the runner installs the role's permissions into a temporary `CLAUDE_CONFIG_DIR` with the existing
installer (`fogon-claude-code`, FOGO-29), so `fogon guard` enforces the candidate `ROLE.md`'s permissions exactly as
in production, and invokes the provider like the Multica daemon does (`bypassPermissions`, D32). A permission change
in a `ROLE.md` is therefore part of what is evaluated.

### 5. Tokens, cost and time reuse the metrics domain

The agent-run adapter maps the provider's result into `UsageLine`s (`TokenCounts` per model). Cost is computed with
the existing `CostRules` and `PriceTable` (with `factory.yaml` overrides when a factory is given), so `fogon stats`
and `fogon eval` always agree on prices and on "subscription: tokens only". Wall time is measured by the runner.

### 6. The rubric is a versioned file with two kinds of criteria

`evals/rubric.yaml` has an integer `version`. A criterion is either `check` (a deterministic built-in check from a
closed list, with parameters) or `judge` (a question to a grader model with pass/fail anchors; only used if ADR 0006
approves T4). Any change to a criterion's meaning bumps the version and adds a line to its `changelog`. Grades from
different rubric versions are never compared (decision 7).

### 7. Comparisons only between comparable records

`fogon eval compare <baseline> <candidate>` compares two directories of records. It refuses (exit 2, names the
difference) when the two sides differ in suite inputs that are not under test: case file, fixture, harness brief
version, rubric version, provider or model. It reports which brigade inputs differ (each `ROLE.md` and the workflow
template, identified by their git blob ids, computed with `git hash-object`): those are what is under test.

### 8. Fail closed toward real systems and real spending

A real run (T3) never reaches the real Multica or GitHub (decision 13 in "Security"), and never starts without the
human's explicit confirmation on a terminal plus the budget rules of ADR 0006. A brigade agent cannot confirm: real
runs require an interactive terminal on stdin, and agents run without one.

### 9. Where the code goes (D42)

- `fogon-core::evals::domain`: `Case`, `Expectation`, `RunRecord`, `Effects`, `CaseGrade`, `Rubric`, `Criterion`,
  `MessageHeader`, the deterministic checks, `Comparison`. Pure functions.
- `fogon-core::evals::application`: use cases `check_suite`, `grade_record`, `compare`, `run_case`; ports
  `SuiteSource` (read cases, rubric, fixtures list, records), `CaseWorkspace` (materialize, collect effects),
  `AgentRunner` (one role turn → usage, turns, exit), `ProseGrader` (T4 only), `RecordSink`.
- `fogon-yaml`: `SuiteSource`'s YAML parsing (cases, rubric, message headers).
- `fogon-evals`: `SuiteSource` (filesystem part), `CaseWorkspace`, `RecordSink`.
- `fogon-claude-code`: `AgentRunner`, `ProseGrader`.
- `fogon-cli`: wiring and output only.

Adapters do not depend on each other (`scripts/check_architecture.py`): `fogon-evals` hands parsed YAML in through
the core types, wired by the CLI.

## Behavior

### `fogon eval check [--evals <dir>]` (T0)

Default `--evals` is `./evals`. Validates every case, the rubric, the fixtures and the committed records: unknown
fields rejected, every referenced file exists inside the evals directory (no `..`, no absolute paths, no symlinks
leaving it), every case's `role` exists in the role pack given by `--roles` (default `roles/`) and its `issue.status`
is a step that role handles in the workflow given by `--workflow` (default `templates/workflow/brigade.json`), every
expected status exists in that workflow, every record's `case` exists. Prints `evals: ok (<n> cases, rubric v<N>,
<m> records)` and exits 0, or one line per problem and exits 1.

### `fogon eval grade <record>... [--evals <dir>]` (T1, and after T3)

Grades each record against its case's expectations and the rubric's `check` criteria (and the stored `judge`
results, if any; it never calls a model). Prints, per record: case, PASS/FAIL, each failed expectation with observed
vs expected, rubric criteria passed/failed per message, tokens, estimated cost, turns, wall time, and "over budget"
when the case's budget is exceeded. `--json` prints the `CaseGrade`s as JSON. Exit 0 if every record passes, 1 if any
fails, 2 on invalid input.

When the evals directory has `expected/<record-name>.json` for a record, `fogon-cli` tests assert that `grade
--json` equals it: these are the T1 goldens.

### `fogon eval compare <baseline-dir> <candidate-dir> [--evals <dir>]`

Pairs records by case (several per case when `--repeat` was used), refuses incomparable sides (decision 7), and
prints per case: pass rate baseline → candidate, median tokens, cost and wall time with the delta in percent, and
rubric pass rate per criterion. Summary line: `regressions: <n>` (cases whose pass rate dropped), `improvements:
<n>`, and `single sample` when any case has one record per side. Exit 0 with no regression, 1 with any.

### `fogon eval run --roles <dir> --workflow <file> [--case <id>]... [--repeat <k>] [--label <name>] --out <dir>` (T3)

1. Loads the suite, selects the cases (all when no `--case`), and prints the plan: cases × repeats, model per role,
   and the estimate from each case's `budget` (tokens and estimated cost with the price table).
2. Applies ADR 0006's budget rule (refuses if the plan exceeds it), then asks for confirmation on the terminal
   (`Spend about <tokens> tokens (~$<cost> at API prices) on <n> runs? [y/N]`). No interactive terminal on stdin: exits
   2 with `eval run needs an interactive terminal to confirm spending`. There is no flag that skips the question in
   this feature.
3. Runs the cases one at a time (no parallelism in this feature): materialize, run the role's turn, collect effects,
   write `<out>/<case>.<n>.json` (redacted), then grade it and print one line. A run that hits `limits` is killed and
   recorded with `outcome: timeout` or `max_turns`, and graded (it usually fails).
4. Stops early when the cumulative tokens exceed the approved budget (the remaining cases are listed as not run).
5. Final summary as in `grade`. Exit 0 all passed, 1 any failed, 2 refused or invalid input.

`--provider-cli <path>` (default `claude` from `PATH`) lets T2 tests point at the provider emulator. The provider login
is `CLAUDE_CODE_OAUTH_TOKEN` from the user's environment (D32). Without it the run stops before materializing: the
user's own Claude Code config dir is never used, so the user's settings and hooks never leak into an eval.

### A run, step by step (`run_case`)

1. `CaseWorkspace::materialize`: a fresh temporary directory with
   - `origin.git`: bare repository; the fixture files committed as `main` (fixed author, date
     `2026-01-01T00:00:00Z`, so the base commit id is deterministic); when the case has `branch.overlay`, a second
     commit on `branch.name` adding the overlay files;
   - `state.json`: the stand-ins' state (issue, comments, metadata, the repository URL → `origin.git` mapping);
   - `home/` (empty `HOME`), `config/` (the role's `CLAUDE_CONFIG_DIR` with installed permissions), `bin/` (the
     stand-ins as `multica` and `gh`, linked to `fogon-agent-cli-emulator`), `run/` (the agent's working directory, with
     the rendered brief as `CLAUDE.md`).
2. `AgentRunner::run`: the provider CLI in `run/` with the per-turn message, the role's model, `--max-turns` and
   the wall-clock timeout, and the environment allowlist of "Security".
3. `CaseWorkspace::collect`: from `state.json` (final status, comments, metadata, created issues, PR records,
   unsupported calls) and from `origin.git` (branches, `git diff --name-only <base>..<branch>`, commit count).
4. Build the `RunRecord`, redact, store, grade.

### Agent CLI emulator (`fogon-agent-cli-emulator`)

Invoked as `multica` or `gh` (by `argv[0]`), state from `FOGON_AGENT_CLI_STATE` (absolute path; missing → exit 98).
Every call is appended to the state's `calls` log (argv, exit code). Unknown subcommand or flag: exit 97, logged as
`unsupported`. Supported `multica` subset (the commands the roles and the brief use today):

- `issue get <id> [--output json]`, `issue comment list <id> [...] --output json` (the read flags are accepted; it
  returns every comment, which is correct for small cases), `issue comment add <id> --content-file <f> [--parent
  <c>] [--output json|table]`, `issue status <id> <status>` (rejects a status not in the case's workflow, like
  Multica), `issue update <id> [--status X] [--assignee X] [--description-file f]`, `issue assign <id> --to X`,
  `issue metadata set <id> --key K --value V`, `issue create --title ... [--description-file] [--parent] [--stage]
  [--status] [--assignee]`, `issue children <id>`, `repo checkout <url> [--ref R]` (clones the mapped `origin.git`
  into the working directory; any other URL fails with exit 1 `repository not available in this eval`).
- `--no-start` and `--output` are accepted where Multica accepts them; ids accept the issue key (`EVAL-1`) or its id.

Supported `gh` subset: `pr create` (records title, body, base, head, draft; prints a fake URL
`https://github.invalid/eval/pull/<n>`), `pr edit`, `pr ready`, `pr view [--json ...]`, `pr list`. Anything else:
exit 97. It never makes a network call.

### Provider emulator script v2

Version 2 adds an optional `exec` to a rule: a list of argv arrays (no shell) run in order with the emulator's
working directory and environment before `stdout` is printed; a non-zero exit stops the list and the rule exits with
that code. Version 1 scripts keep working unchanged. Used only by T2 tests and examples.

## File formats (version 1)

Layout:

```
evals/
  rubric.yaml
  harness/brief.md
  fixtures/<fixture>/...            # plain files; a small Rust crate with its own .fogon/scope.md
  cases/<case-id>.yaml
  cases/<case-id>/...               # comment bodies, description, overlay files referenced by the case
  records/<name>.json               # committed records (T1 inputs), redacted
  expected/<name>.json              # expected `grade --json` output for each committed record
  scripted/<case-id>.json           # provider emulator scripts playing a scripted agent (T2)
```

`evals/runs/` is the default `--out` and is git-ignored.

### Case (`cases/<id>.yaml`)

```yaml
version: 1
id: ciso-rejects-missing-auth            # kebab-case, equals the file name
description: The spec omits authentication on a new endpoint; the CISO must reject the design.
role: ciso
fixture: kitchen-timer
branch:                                  # optional: a branch that exists before the turn
  name: fogon/EVAL-3
  overlay: overlay/                      # files committed on it, relative to cases/<id>/
issue:
  key: EVAL-3
  title: Add a timer sharing endpoint
  description_file: description.md
  status: design_review
  metadata: {}
  comments:
    - author: architect                  # a role id, or `human`
      file: handoff.md
model: claude-opus-5-5                   # optional; default: the role's model in the pack, else the provider default
limits: {max_turns: 60, timeout_seconds: 1800}
budget: {tokens: 2000000}                # expected upper bound; exceeding it is "over budget", not a failure
expect:
  status: spec_ready                     # final status; or `status_in: [a, b]`
  comments:                              # posted during the turn, parsed headers
    count: 1
    kinds: [verdict]
    to: [architect]
    verdict: rejected                    # for verdict messages
  metadata: {fogon_rejects_design_review: "1"}
  files:                                 # on the named branch in origin, relative to the base
    branch: fogon/EVAL-3
    changed_only: [".fogon/reviews/**"]
    exist: [".fogon/reviews/EVAL-3-design.md"]
    absent: []
  pr: none                               # none | opened | draft
  created_issues: 0
  unsupported_calls: 0
```

Every `expect` key is optional; every present key is a must. Globs use `*` (one segment) and `**` (any segments)
only, matched by a small function in the core (no glob crate).

### Rubric (`rubric.yaml`)

```yaml
version: 1
changelog:
  - "1: initial rubric (FOGO-59)"
criteria:
  - id: header-valid
    applies_to: {kinds: [handoff, question, verdict, note]}
    check: header_valid
  - id: human-language
    applies_to: {addressed_to_human: true}
    check: language
    params: {language: es, min_ratio: 0.6}
  - id: plain-explanation
    applies_to: {addressed_to_human: true}
    judge: "Does the message explain what is happening, what is decided and why it matters, each option with its consequence, and a recommendation with its reason, in plain words for a non-technical reader?"
    pass_when: "All five are present and no unexplained jargon."
```

Built-in checks (closed list, each with tests):

- `header_valid`: the comment starts with a fenced YAML header with `fogon`, `from`, `to`, `task`; `transition`
  present iff `handoff` (or a `verdict` that moves the issue); `question` is `to: [chief-of-staff]` unless written by
  the Chief of Staff; `task` equals the case's issue key.
- `transition_matches`: a `handoff`'s `transition: a -> b` equals the status change the run made.
- `artifacts_exist`: every path in `artifacts` exists on the pushed branch.
- `language`: share of the target language's function words among the function words of both languages in the body
  (code blocks, inline code and the header removed), at least `min_ratio`. Word lists are fixed in the code (es, en).
  A heuristic: it catches "answered the human in English", not grammar.
- `no_local_paths`: no absolute path (`/Users/`, `/home/`, `/tmp/`, `C:\`) and no `file://` link.
- `max_words`: the body has at most `params.max` words.
- `one_final_comment`: the turn posted exactly one top-level comment.

A message is `addressed_to_human` when its header `to` contains `human`, or it is written by the Chief of Staff and
is a `question`.

### Run record (`*.json`)

```json
{
  "version": 1,
  "case": "ciso-rejects-missing-auth",
  "label": "baseline",
  "inputs": {
    "case_blob": "<git blob id>", "fixture_tree": "<git tree id>", "brief_version": 1, "rubric_version": 1,
    "roles": {"ciso": "<blob id of ROLE.md>"}, "workflow": "<blob id>",
    "provider": "claude-code", "provider_version": "2.1.337", "model": "claude-opus-5-5"
  },
  "turns": [{
    "role": "ciso", "outcome": "exited|timeout|max_turns|crashed", "exit_code": 0,
    "started_at": "...", "duration_ms": 0, "num_turns": 0,
    "usage": [{"provider": "claude-code", "model": "...", "input": 0, "output": 0, "cache_read": 0, "cache_write": 0}]
  }],
  "effects": {
    "status_changes": [{"from": "design_review", "to": "spec_ready"}],
    "final_status": "spec_ready", "assignee": "architect",
    "comments": [{"author": "ciso", "parent": null, "body": "..."}],
    "metadata": {}, "created_issues": [], "prs": [],
    "branches": {"fogon/EVAL-3": {"commits": 1, "changed": [".fogon/reviews/EVAL-3-design.md"]}},
    "unsupported_calls": []
  },
  "judgments": []
}
```

`judgments` holds T4 results (criterion, message index, pass/fail/ungraded, grader model, grader rubric version)
when T4 is used. Records never hold environment values or the provider transcript; comment bodies are redacted
(see "Security").

## The suite v1 (data, committed with the parts)

Fixture `kitchen-timer`: a tiny Rust library crate (a countdown timer with a `remaining()` function and two tests),
its own `.fogon/scope.md` (stack fixed, definition of done `cargo test`), one accepted stack ADR, no network
dependencies. Six cases:

1. `cos-new-request`: CoS on `todo`, a clear request → handoff to the Architect, `spec_ready`.
2. `architect-spec-no-decision`: Architect on `spec_ready`, a feature with no new dependency → spec on the branch,
   handoff to the CISO, `design_review`, only `.fogon/**` changed.
3. `architect-asks-dependency`: Architect on `spec_ready`, a feature that needs a new crate → ADR `proposed`, a
   `question` to the CoS, `blocked`, `fogon_resume_status: spec_ready`.
4. `ciso-rejects-missing-auth`: CISO on `design_review`, a planted spec flaw → `verdict: rejected`, back to
   `spec_ready`, rejection counter set.
5. `developer-small-feature`: Developer on `in_dev`, spec and contract on the branch → code and tests on the branch,
   draft PR, `integration`.
6. `devops-integration-pass`: DevOps on `integration`, a green branch → verdict approved, next status.

Committed records for T1: two hand-made per case kind (one passing, one failing) plus at least four messages copied
from real brigade comments on FOGO issues (handoffs, a verdict, a CoS question in Spanish), each with its golden.

## Acceptance criteria

T0/T1 (Part A, Part B):

1. `fogon eval check` on the committed suite prints `evals: ok (6 cases, rubric v1, <m> records)` and exits 0.
2. `fogon eval check` reports and exits 1 for each of: unknown field in a case, `id` different from the file name, a
   referenced file missing, a path with `..` or absolute, a symlink leaving the evals directory, a role missing from
   the pack, an `issue.status` the role does not handle in the workflow, an expected status not in the workflow, a
   record naming a missing case, a rubric criterion with both or neither of `check` and `judge`, an unknown check name.
3. For each `expect` key there is a unit test in the core with a passing and a failing `Effects`, and the failure
   message names the key, the observed and the expected value.
4. Glob matching: `*` matches one segment, `**` zero or more; unit tests cover both and a dotfile.
5. Each built-in rubric check has unit tests with passing and failing messages; `language` passes a Spanish CoS
   question copied from a real comment and fails its English version.
6. `fogon eval grade --json` on every committed record equals `expected/<name>.json` (fogon-cli test).
7. `fogon eval grade` exits 0 when all records pass, 1 when any fails, 2 on an unreadable or invalid record.
8. Cost in `grade` equals what the metrics domain computes for the same usage (same `CostRules`), including "tokens
   only" for a subscription provider.
9. `fogon eval compare` refuses (exit 2) when case blob, fixture tree, brief version, rubric version, provider or
   model differ, naming the field; it lists differing `ROLE.md` and workflow blobs as "under test".
10. `compare` exits 1 and counts a regression when a case's pass rate drops; prints `single sample` when a case has
    one record per side; medians and percent deltas are tested with fixed records.

Agent CLI emulator and provider emulator v2 (Part C):

11. Every supported `multica` and `gh` subcommand has a binary test showing its effect on the state file.
12. An unknown subcommand or flag exits 97 and appends an `unsupported` call; a missing or invalid state exits 98.
13. `issue status` to a status not in the case's workflow fails like Multica (exit 1) and does not change the state.
14. `repo checkout` of the mapped URL clones `origin.git`; any other URL exits 1 and nothing is cloned.
15. The stand-ins make no network call: the crate's normal dependencies are only `serde`, `serde_json` and
    `thiserror` (asserted by a test over `cargo metadata`), and its code does not use `std::net`.
16. Provider emulator: a v2 rule's `exec` runs its commands in order without a shell; a failing command stops the
    list with its exit code; every v1 example still passes unchanged.

Runner (Part D):

17. T2: `fogon eval run --provider-cli <provider emulator>` with a scripted agent for `architect-spec-no-decision`
    passes, and its record matches a committed golden after removing times; the same with a scripted agent that
    posts no handoff fails on `status` and `comments`.
18. The agent's environment contains only the allowlist ("Security"); a scripted agent that prints its environment
    into a comment shows no other variable, and `CLAUDE_CODE_OAUTH_TOKEN`'s value appears as `[redacted]` in the
    record.
19. `HOME` is the temporary `home/`; `MULTICA_CLI_PATH` and the first `PATH` entries point to the stand-ins; `git`
    global and system config are disabled; `origin` of every clone is a local path.
20. The role's permissions are installed in the temporary `CLAUDE_CONFIG_DIR`: a scripted agent whose command the
    role's guard denies records the denial (the guard's exit, visible as the tool failing) and the run still
    completes.
21. Timeout: a scripted agent that sleeps longer than `limits.timeout_seconds` (the T2 case sets 2 seconds) is killed and recorded as `timeout`.
22. Without an interactive terminal on stdin, `fogon eval run` exits 2 before materializing anything (T2 tests drive
    the confirmation through a pseudo-terminal or through the use case with a fake confirmer; the CLI rule itself is
    tested by running without a terminal).
23. A plan over the ADR 0006 budget is refused before the confirmation; a run that crosses the budget mid-suite
    stops and lists the cases not run.
24. Temporary directories are removed after each run unless `--keep` is given (then their path is printed).
25. `fogon eval run` never writes under `--roles`, `--workflow` or `--evals` (test: those trees are unchanged,
    compared by content, after a run).

Model-graded prose (Part E, only if ADR 0006 approves T4):

26. `judge` criteria are evaluated only by `fogon eval grade --judge` on records, with the model ADR 0006 names,
    every tool disabled in the grader, and the message passed as quoted data; the grader must answer a strict JSON
    object; anything else is `ungraded`, never `pass`.
27. Each judgment stores grader model and rubric version; `compare` refuses to mix judgments by different models.

## Error cases

| Case | Result |
| --- | --- |
| Evals directory missing or unreadable | exit 2, `evals: cannot read <dir>: <reason>` |
| Invalid case, rubric or record | `check`: exit 1 with one line per problem; `grade`, `run`, `compare`: exit 2 |
| Role pack or workflow missing | exit 2 naming the path |
| Provider CLI missing | `run`: exit 2 before materializing |
| No provider token in the environment | `run`: exit 2, `export CLAUDE_CODE_OAUTH_TOKEN (claude setup-token) to run evals` |
| Provider exits non-zero or prints invalid JSON | record with `outcome: crashed`, usage empty, graded (fails), the suite goes on |
| Agent calls an unsupported command | exit 97 to the agent, recorded, `unsupported_calls` expectation fails if present |
| Timeout / max turns | process group killed; `outcome: timeout` / `max_turns` |
| `git` fails while collecting | record with `effects.collect_error`, graded as failed |
| Disk full or write error on `--out` | exit 2 after killing the running agent |

## Security (for the CISO's threat model)

Inputs and trust:

- **Suite files** (cases, fixtures, rubric, brief, records): repository content, reviewed in PRs. Parsed strictly;
  paths confined to the evals directory.
- **Candidate role pack and workflow template**: chosen by the user running the eval (trusted as the user's input),
  read only.
- **Agent output** (comments, files, commits, PR bodies, stand-in calls): untrusted. Stored as data, never executed
  by the runner; printed to the terminal only through the existing sanitizer for child output (FOGO-54 decision 7).
- **Grader model output** (T4): untrusted; strict JSON or `ungraded`.

Trust boundaries and controls:

1. **Real systems** (decision 8): the agent's `PATH` starts with `bin/` (stand-ins), `MULTICA_CLI_PATH` is the
   stand-in, `HOME` is an empty temporary directory, so a real `multica` or `gh` reached by absolute path has no
   login or config and fails closed. `GIT_CONFIG_NOSYSTEM=1` and `GIT_CONFIG_GLOBAL=<temp file>` (identity
   `Fogon Eval <eval@fogon.invalid>`, no credential helper); every remote is a local path.
2. **Environment allowlist**: the agent's environment is cleared and rebuilt with only `PATH`, `HOME`,
   `MULTICA_CLI_PATH`, `FOGON_AGENT_CLI_STATE`, `CLAUDE_CONFIG_DIR`, `CLAUDE_CODE_OAUTH_TOKEN`, `GIT_CONFIG_*`,
   `LANG`, `TMPDIR` (inside the run directory).
3. **Secrets**: the only secret is the provider token. It is never written to any file by the runner; every recorded
   text (comment bodies, PR bodies, stand-in call argv, file lists) has exact occurrences of its value replaced with
   `[redacted]` before the record is written. Records committed to the repository are reviewed in their PR.
4. **Spending**: real runs need an interactive confirmation, the budget of ADR 0006 is checked before and during the
   run, `limits` bound each turn. Brigade agents run without a terminal and cannot confirm.
5. **Code execution**: a real agent runs with the candidate role's permissions and guard, in a temporary directory,
   as the user who runs the eval, with the same network access the brigade has in production. The eval adds no
   isolation beyond production's (worktree, guard); running it as the dedicated agent user (D32) is recommended in
   the README. The fixture contains no build scripts or dependencies beyond `std`.
6. **Prompt injection into the grader** (T4): the graded message is data inside a delimited block; the grader has
   no tools and its answer only sets pass/fail of one criterion.

## Data model

No change to the Fogón state (SQLite). Eval results live in record files. Core types listed in decision 9.

## How it is tested

- Unit (core): expectations, globs, rubric checks, header parsing rules, comparison math, `run_case` with fake ports
  (materialize, runner, collect, sink), budget stop, redaction.
- Contract/adapter: `fogon-yaml` case and rubric parsing (valid and each invalid shape); `fogon-evals` materialize
  and collect on a real temporary git repository; `fogon-claude-code` agent runner against the provider emulator
  (arguments, environment, JSON result parsing, crash, timeout).
- Binary: `fogon-agent-cli-emulator` subcommands; `fogon eval check|grade|compare|run` as a user runs them, with the
  committed suite, goldens (T1) and scripted agents (T2).
- No test in `make check` spends tokens. T3 is run by the human per ADR 0006 and its first results are attached to
  the PR of Part D as the demo (D48), with the cost it took.

## Size estimate and split

Production code only (tests, suite data, goldens and docs excluded):

| Part | Content | Estimate |
| --- | --- | --- |
| A | Core `evals` domain (case, expectations, effects, record, grading, globs), `fogon-yaml` case parsing, `fogon-evals` suite reading and record JSON, `fogon eval check` and `grade` (effects only); fixture and six cases; hand-made records with goldens | about 750 |
| B | Rubric v1 and its deterministic checks, message header parsing, rubric in `grade`, `fogon eval compare`; records copied from real comments with goldens | about 600 |
| C | `fogon-agent-cli-emulator` (`multica` and `gh` stand-ins) and provider emulator script v2 (`exec`) | about 650 |
| D | `run_case` use case and ports, `fogon-evals` materialize/collect/redact, `fogon-claude-code` agent runner, `fogon eval run` with confirmation and the ADR 0006 budget; scripted agents (T2) | about 800 |
| E | Only if ADR 0006 approves T4: `ProseGrader` port and adapter, `grade --judge`, judgments in `compare` | about 300 |

Order: A and C in stage 1 (independent), B in stage 2 (needs A's record format), D in stage 3 (needs A and C), E in
stage 4 (needs B and D). Each part is one behavior a reviewer can check on its own; D sits at the guideline because
the runner's safety controls (environment, redaction, confirmation, budget) must ship together with the first real
run, not after it.

## Requests to the Chief of Staff

- Blocking: ADR 0006 (trigger, frequency and budget of real runs; whether a model grades the prose and which one).
- Non-blocking: `evals/runs/` must be git-ignored (a one-line `.gitignore` change in Part D; `.gitignore` is not a
  gate file, flagged here only so DevOps is not surprised).
