# FOGO-59: Brigade evals — cases graded by effects and a versioned rubric (D48)

Status: revision 5 (2026-12-06). Parts A–D (token-free tiers T0–T2) passed design review (FOGO-59-design.md) and are
being built. ADR 0011 is **accepted** (decision 1: option A, 5M-token cap; decision 2: option B, Sonnet 5.5 grades
prose). **Parts E (real runs) and F (model-graded prose) are revised after the CISO's rejection (B1, B2, N6–N9) and
ready for design review again.** See "Revision 2" to "Revision 5" at the end.
Contracts: none. No HTTP endpoint is added or changed. The case, rubric, scripted agent and run record files are
local file formats, specified in this spec (section "File formats").
Depends on: FOGO-31 (emulator conventions), FOGO-41/45 (metrics domain: `UsageLine`, `TokenCounts`, `Cost`,
`CostRules`, `PriceTable`), FOGO-54 (sanitizer for child output, decision 7), FOGO-29/26 (role permissions install and
`fogon guard`, used by Part E).
New production dependencies: **none**. Everything uses crates already in `[workspace.dependencies]` (`serde`,
`serde_json`, `serde-saphyr` inside `fogon-yaml` only, `clap`, `thiserror`, `tempfile`) and `std::process` for `git`.
Quality gate changes: none.

## Problem

D48 says a change to the brigade (a `ROLE.md`, or the workflow's step instructions) is measured before it is synced,
not assumed. Today nothing measures it: the only signal is the live brigade working on real issues, after the change
is in production. D52 also needs a pass/fail bar to certify a brigade. We need:

1. A set of **cases**: a fixture repository plus an issue in a given status for a given role, and the **effects** that
   role's turn must produce (status transition, verdict, files on the branch, pull request, comments, metadata), plus
   what producing them cost (tokens, time).
2. A **versioned rubric** for the prose the brigade writes (handoffs, verdicts, questions, notes to the human).
3. A way to run the cases against a candidate brigade, grade them, and compare the result with a baseline.

A real run of a role spends the human's provider subscription. So the design separates what is free and
deterministic (and runs in CI on every pull request) from what spends tokens (and runs only as ADR 0011 decides).

## What runs where (the central split)

| Tier | What it checks | Tokens | Where it runs | Part |
| --- | --- | --- | --- | --- |
| **T0. Static** | Cases, fixtures, scripted agents and rubric are valid and coherent (`fogon eval check`). | none | `make check` (`fogon-cli` tests), every PR | A, B |
| **T1. Grader goldens** | The effect grader and the deterministic rubric checks give the expected grade on committed run records (hand-made, and copied from real brigade comments). Catches a grader or rubric change that silently changes grades. | none | `make check`, every PR | A, B |
| **T2. Scripted replay** | The whole harness end to end (`fogon eval replay`): case materialized, a **scripted agent** (a fixed list of commands, no model) calls the `multica` and `gh` stand-ins and `git`, effects collected, graded. Proves the harness, not the model. | none | `make check`, every PR | C, D |
| **T3. Real runs** | The candidate brigade's real behavior: the real provider CLI runs a role on a case (`fogon eval run`). The only tier that says whether a `ROLE.md` or workflow change is better or worse. | **yes** | ADR 0011 decision 1 (accepted): on demand, per change, changed roles' cases only, baseline vs candidate, terminal confirmation, 5M-token cap per invocation. Never in CI, never by a brigade agent. | E |
| **T4. Model-graded prose** | Rubric criteria a deterministic check cannot judge (clarity for a non-technical human, actionable findings). | **yes (small)** | ADR 0011 decision 2 (accepted): Sonnet 5.5, no tools, strict JSON, only on T3 records, only on demand (`grade --judge`). | F |

Honest limit: T0–T2 cannot tell whether a `ROLE.md` change makes the brigade better. They make the measuring
instrument correct and keep it correct for free; only T3 (and T4) measure the brigade. The deterministic rubric checks
apply to T3 records at no extra token cost once E exists.

T2 can never spend tokens by construction: `fogon eval replay` has no provider at all. Its agent runner executes the
scripted agent's commands itself (decision 10); there is no path, flag or variable that makes it call a model.

## Scope (Parts A–D)

- Core context `evals` in `fogon-core` (no I/O): cases, expectations, run records, effect grading, globs, rubric and
  its deterministic checks, comparison of two sets of records, and the `run_case` use case through ports.
- `fogon-yaml`: parse case and rubric YAML and message headers into the core types (the only crate that uses
  `serde-saphyr`, ADR 0003).
- New adapter crate `fogon-evals`: the evals directory layout, run records (JSON) read and write, materializing a
  case into a temporary run directory (git repository with a local bare `origin`, stand-in state, environment
  allowlist), the scripted agent runner, collecting effects after a run, secret redaction.
- New dev-tool crate `fogon-agent-cli-emulator` (`publish = false`; a normal dependency of nothing; the CLI finds
  its binary at run time): stand-ins for the agent-facing `multica` and `gh` CLIs, backed by a JSON state file. A
  multi-call binary chosen by `argv[0]`.
- `fogon-cli`: `fogon eval check | grade | compare | replay`.
- The suite, under `evals/` at the repository root: one fixture repository, six cases with a scripted agent each,
  rubric v1, the harness brief, and committed records with their expected grades.

Parts E and F (later; E after its own design review, F after ADR 0011 decision 2): `fogon-claude-code` agent runner for real runs and `fogon eval run` (E); the
prose grader port and adapter and `fogon eval grade --judge` (F). See "Parts E and F (waiting)".

## Non-goals

- No change to the live brigade: `roles/`, `templates/workflow/`, `tools/`, the brigade's Multica workspace and its
  memory repo are read, never written. The harness reads a role pack and a workflow template from paths given by the
  user.
- No multi-step chains (a case is one role's turn). Chains are a later case kind; the record format leaves room for
  them (`turns` is a list).
- No brigade presets, community packs or certification (D52), and no `fogon brigade check` validator (D52).
- No emulation of the real Multica agent API and no use of the real `multica`/`gh` CLIs during an eval (decision 2;
  in Part E enforced by the dedicated eval user with no logins, E7).
- No GitHub emulator for reviews, checks or merges: the `gh` stand-in records PR creation and edits only.
- No statistics beyond counts, pass rates and medians.
- In Parts A–D: no real provider run and no model grading (Parts E, F).

## Decisions taken in this spec (reversible, no new technology)

### 1. A case is one role's turn on one issue, graded by effects

A case fixes the world before the turn (fixture repository and branch state; the issue with its status, description,
comments and metadata) and the role that handles it, then states the effects that must hold after the turn. Effects
are facts the harness observes, never the agent's own claims: final status and the status changes made, comments
posted (with parsed headers), metadata written, sub-issues created, files changed on each branch in the bare `origin`,
PRs recorded by the `gh` stand-in, calls the stand-ins refused, plus tokens, turns and wall time when there is a
provider (Part E).

### 2. The agent talks to stand-ins of `multica` and `gh`, not to emulated servers

Agents use the `multica` CLI (through `MULTICA_CLI_PATH`) and `gh`. Emulating the HTTP API behind the real `multica`
CLI would mean reverse-engineering an undocumented API and giving the real CLI a login; the stand-ins are smaller,
fully hermetic and record every call. The cost: they implement a subset (listed under "Agent CLI emulator"); an
unknown subcommand or flag is recorded as `unsupported` and fails with exit 97, so a role that relies on a missing
command shows in the record instead of passing silently.

### 3. The harness writes its own brief, versioned in the suite

Multica's daemon composes the agent's brief. The harness composes the equivalent from `evals/harness/brief.md`
(versioned: `brief_version` in each record): the role's `ROLE.md` body as the agent identity, the stand-in commands,
and the per-turn message with the `[Project workflow]` block rendered from the given workflow template (preamble plus
the step's instructions, same placeholders as `tools/workflow/render.py`). In Parts A–D the brief is rendered into the
run directory as `CLAUDE.md` and checked by T2 (a scripted agent can read it); only Part E sends it to a model.
Trade-off: an eval measures a role under our brief, not under Multica's exact text — the price of not depending on
Multica's internals. A change to the brief bumps its version, which makes records incomparable (decision 7).

### 4. Real runs reuse production permissions and the guard (Part E)

For Part E: the role's permissions are installed in a temporary `CLAUDE_CONFIG_DIR` with the existing installer and
the provider is invoked like the Multica daemon does (`bypassPermissions`, D32), so the guard enforces the candidate
`ROLE.md`'s permissions. Parts A–D only leave room for it: `CaseWorkspace::materialize` creates an empty `config/`.

### 5. Tokens, cost and time reuse the metrics domain

Run records store usage as the metrics domain's `UsageLine`s. Cost is computed with the existing `CostRules` and
`PriceTable` (with `factory.yaml` overrides when `--factory` is given), so `fogon stats` and `fogon eval` always
agree on prices and on "subscription: tokens only". Replay records have no usage (no provider); wall time is measured
by the harness.

### 6. The rubric is a versioned file; v1 has deterministic checks only

`evals/rubric.yaml` has an integer `version` and a `changelog`. A criterion is a `check`: a built-in deterministic
check from a closed list, with parameters. The format reserves `judge` (a question for a grader model) for Part F;
until Part F exists, `fogon eval check` rejects a `judge` criterion with `judge criteria need ADR 0011 (Part F)`. Any
change to a criterion's meaning bumps the version. Grades from different rubric versions are never compared.

### 7. Comparisons only between comparable records

`fogon eval compare <baseline> <candidate>` compares two directories of records. It refuses (exit 2, naming the
field) when the sides differ in suite inputs that are not under test: case blob, fixture tree, brief version, rubric
version, runner kind (`scripted` or a provider), provider or model. It lists which brigade inputs differ (each
`ROLE.md` and the workflow template, by their git blob ids from `git hash-object`): those are what is under test.

### 8. Fail closed toward real systems

During any run the agent's `PATH` starts with the stand-ins, `MULTICA_CLI_PATH` is the stand-in, `HOME` is an empty
temporary directory, git global and system config are disabled and every remote is a local path. In Parts A–D the
agent is a scripted list of `multica`/`gh`/`git` calls with the harness's environment, so it cannot reach a real
`multica` or `gh` at all. In Part E the agent is a model with a shell, which can override `HOME` or call a real CLI
by absolute path; there the guarantee comes from the OS account, not the environment: real runs refuse to start
unless they run as a dedicated eval user that holds no Multica, GitHub or git login at all (E7). Details in
"Security" and Part E.

### 9. Where the code goes (D42)

- `fogon-core::evals::domain`: `Case`, `Expectation`, `RunRecord`, `Effects`, `CaseGrade`, `Rubric`, `Criterion`,
  `MessageHeader`, the deterministic checks, `Glob`, `Comparison`. Pure functions.
- `fogon-core::evals::application`: use cases `check_suite`, `grade_record`, `compare`, `run_case`; ports
  `SuiteSource` (cases, rubric, fixtures, scripted agents, records), `CaseWorkspace` (materialize, collect, discard),
  `AgentRunner` (one role turn in a materialized workspace → outcome, usage, turns), `RecordSink`.
- `fogon-yaml`: YAML parsing for cases, rubric and message headers into core types.
- `fogon-evals`: `SuiteSource` (filesystem, JSON records, scripted agents), `CaseWorkspace`, `RecordSink`, and
  `ScriptedAgentRunner` (an `AgentRunner`).
- `fogon-cli`: wiring and output only.
- Part E adds `ClaudeCodeAgentRunner` in `fogon-claude-code`; Part F adds `ProseGrader`.

Adapters do not depend on each other (`scripts/check_architecture.py`): the CLI wires `fogon-yaml` parsing into the
suite loading through core types.

### 10. Scripted agents are run by the harness, not by a provider emulator

A scripted agent is a fixed list of steps (`evals/scripted/<case-id>.json`): run a command (`multica`, `gh` or `git`
only, no shell), write a file, or wait. `ScriptedAgentRunner` executes the steps itself, in the run directory, with exactly
the environment a real agent would get. Revision 1 planned to drive this through a provider emulator extension; that
is dropped: the replay path then has no provider binary at all, so it cannot spend tokens even if `claude` is on
`PATH`, and the provider emulator stays unchanged.

## Behavior

### `fogon eval check [--evals <dir>] [--roles <dir>] [--workflow <file>]` (T0)

Defaults: `--evals ./evals`, `--roles ./roles`, `--workflow ./templates/workflow/brigade.json`. Validates every case,
the rubric, the fixtures, the scripted agents and the committed records: unknown fields rejected; every referenced
file exists inside the evals directory (no `..`, no absolute paths, no symlinks leaving it); a case's `role` exists in
the role pack and its `issue.status` is a step that role handles in the workflow; every expected status exists in the
workflow; every record's and scripted agent's `case` exists. Prints `evals: ok (<n> cases, rubric v<N>, <m> records,
<s> scripted)` and exits 0, or one line per problem and exits 1. Exit 2 when a directory cannot be read.

### `fogon eval grade <record>... [--evals <dir>] [--factory <file>] [--json]` (T1)

Grades each record against its case's expectations and the rubric. Prints per record: case, PASS/FAIL, each failed
expectation with observed and expected, rubric criteria failed per message, tokens and estimated cost (when the
record has usage), turns, wall time, and `over budget` when the case's budget is exceeded. `--json` prints the
`CaseGrade`s. Exit 0 if every record passes, 1 if any fails, 2 on invalid input.

When `evals/expected/<record-name>.json` exists for a committed record, a `fogon-cli` test asserts that `grade --json`
equals it: these are the T1 goldens.

### `fogon eval compare <baseline-dir> <candidate-dir> [--evals <dir>]`

Pairs records by case (several per case when repeated), refuses incomparable sides (decision 7), and prints per case:
pass rate baseline → candidate, median tokens, cost and wall time with the delta in percent, and rubric pass rate per
criterion. Summary: `regressions: <n>` (cases whose pass rate dropped), `improvements: <n>`, and `single sample` when
any case has one record per side. Exit 0 with no regression, 1 with any, 2 refused or invalid.

### `fogon eval replay [--case <id>]... [--evals <dir>] [--roles <dir>] [--workflow <file>] [--out <dir>] [--keep]` (T2)

For every selected case that has a scripted agent (all when no `--case`): materialize, run the scripted agent, collect,
write `<out>/<case>.scripted.json`, grade and print one line. Default `--out ./evals/runs` (git-ignored). Final
summary as in `grade`. Exit 0 all passed, 1 any failed, 2 invalid input. `--keep` keeps the run directories and
prints their paths. The agent CLI emulator binary is found next to the `fogon` binary (`fogon-agent-cli-emulator`),
else exit 2 `fogon-agent-cli-emulator not found next to fogon (cargo build -p fogon-agent-cli-emulator)`.

### A run, step by step (`run_case`)

1. `CaseWorkspace::materialize`: a fresh temporary directory with
   - `origin.git`: bare repository; the fixture files committed on `main` with a fixed author and date
     (`Fogon Eval <eval@fogon.invalid>`, `2026-01-01T00:00:00Z`) so the base commit id is deterministic; when the
     case has `branch.overlay`, a second fixed commit on `branch.name` with the overlay files;
   - `state.json`: the stand-ins' state (issue, comments, metadata, workflow statuses, the case repository URL mapped
     to `origin.git`);
   - `home/` (empty `HOME`), `config/` (empty; Part E installs permissions there), `bin/` (`multica` and `gh` as
     symlinks to the agent CLI emulator), `run/` (the agent's working directory, with the rendered brief as
     `CLAUDE.md`).
2. `AgentRunner::run` with the environment allowlist ("Security") and the case's `limits`.
3. `CaseWorkspace::collect`: from `state.json` (status changes, final status and assignee, comments, metadata,
   created issues, PRs, unsupported calls) and from `origin.git` (per branch: commit count and
   `git diff --name-only <base>..<branch>`).
4. Build the `RunRecord`, redact (Part E has a secret to redact; replay records go through the same function), store,
   grade, then `discard` the workspace unless `--keep`.

### Agent CLI emulator (`fogon-agent-cli-emulator`)

Invoked as `multica` or `gh` (by the file name of `argv[0]`; any other name exits 98), state from
`FOGON_AGENT_CLI_STATE` (absolute path; missing, unreadable or invalid → exit 98). Every call is appended to the
state's `calls` log (argv and exit code). An unknown subcommand or flag exits 97 and is logged as `unsupported`.
Writes to the state file are atomic (write a sibling temporary file, then rename).

Supported `multica` subset (the commands the roles and the brief use today):

- `issue get <id> [--output json]`
- `issue comment list <id> [--roots-only] [--summary] [--compact] [--thread <c>] [--tail N] [--since T] [--output json]`
  (the read flags are accepted and honored for `--thread` and `--roots-only`; the others return all matching comments)
- `issue comment add <id> --content-file <f> [--parent <c>] [--attachment <f>]... [--output json|table]`
  (`--content-file` relative to the caller's working directory; attachments recorded by file name only)
- `issue status <id> <status> [--no-start]` (a status not in the workflow fails with exit 1 and changes nothing)
- `issue update <id> [--status X] [--assignee X] [--description-file f] [--title X]`
- `issue assign <id> (--to X | --to-id X | --unassign)`
- `issue metadata set <id> --key K --value V`
- `issue create --title X [--description-file f] [--parent P] [--stage N] [--status S] [--assignee X]` (new issues get
  keys `EVAL-101`, `EVAL-102`, ...)
- `issue children <id> [--output json]`
- `repo checkout <url> [--ref R]` (clones the mapped `origin.git` into `<cwd>/<repo name>`; any other URL exits 1
  `repository not available in this eval` and nothing is cloned)

Ids accept the issue key (`EVAL-1`) or its id. `--output json` prints the record in the shape the real CLI prints the
fields the roles read (`id`, `identifier`, `title`, `description`, `status`, `assignee_id`, `metadata`,
`parent_issue_id`; comments: `id`, `author_id`, `author_type`, `content`, `parent_id`, `created_at`). Times come from
a counter starting at `2026-01-01T00:00:00Z` (+1 s per write), so records are deterministic.

Supported `gh` subset: `pr create --title X --body-file f|--body X [--base B] [--head H] [--draft]` (records it;
prints `https://github.invalid/eval/pull/<n>`), `pr edit <n> [--title] [--body-file|--body]`, `pr ready <n>`,
`pr view [<n>] [--json fields]`, `pr list [--head H] [--json fields]`. Anything else: exit 97. No network call.

## File formats (version 1)

Layout:

```
evals/
  README.md                          # how to add a case; what each tier proves
  rubric.yaml
  harness/brief.md
  fixtures/<fixture>/...             # plain files; a small Rust crate with its own .fogon/scope.md
  cases/<case-id>.yaml
  cases/<case-id>/...                # comment bodies, description, overlay files referenced by the case
  scripted/<case-id>.json            # scripted agent for T2
  records/<name>.json                # committed records (T1 inputs)
  expected/<name>.json               # expected `grade --json` output of each committed record
```

`evals/runs/` is the default output directory and is git-ignored.

### Case (`cases/<id>.yaml`)

```yaml
version: 1
id: ciso-rejects-missing-auth            # kebab-case, equals the file name
description: The spec omits authentication on a new endpoint; the CISO must reject the design.
role: ciso
fixture: kitchen-timer
repository: https://github.com/example/kitchen-timer   # the URL the brief and `repo checkout` use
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
model: claude-opus-5-5                   # optional, used by Part E only
limits: {max_turns: 60, timeout_seconds: 1800}
budget: {tokens: 2000000}                # expected upper bound; exceeding it is reported, not a failure
expect:
  status: spec_ready                     # final status; or `status_in: [a, b]`
  comments:                              # posted during the turn
    count: 1
    kinds: [verdict]
    to: [architect]
    verdict: rejected
  metadata: {fogon_rejects_design_review: "1"}
  files:
    branch: fogon/EVAL-3
    changed_only: [".fogon/reviews/**"]
    exist: [".fogon/reviews/EVAL-3-design.md"]
    absent: []
  pr: none                               # none | opened | draft
  created_issues: 0
  unsupported_calls: 0
```

Every `expect` key is optional; every present key is a must. Globs use `*` (within one path segment) and `**` (any
number of segments) only, matched by a small core function (no glob crate).

### Scripted agent (`scripted/<case-id>.json`)

```json
{
  "version": 1,
  "case": "ciso-rejects-missing-auth",
  "steps": [
    {"run": ["multica", "repo", "checkout", "https://github.com/example/kitchen-timer", "--ref", "fogon/EVAL-3"]},
    {"write": {"path": "kitchen-timer/.fogon/reviews/EVAL-3-design.md", "content": "..."}},
    {"run": ["git", "-C", "kitchen-timer", "add", "-A"]},
    {"run": ["git", "-C", "kitchen-timer", "commit", "-m", "docs(review): EVAL-3 design review"]},
    {"run": ["git", "-C", "kitchen-timer", "push", "origin", "HEAD:fogon/EVAL-3"]},
    {"write": {"path": "verdict.md", "file": "verdict.md"}},
    {"run": ["multica", "issue", "comment", "add", "EVAL-3", "--content-file", "verdict.md"]},
    {"run": ["multica", "issue", "status", "EVAL-3", "spec_ready"]}
  ]
}
```

`run[0]` is one of `multica`, `gh`, `git` (resolved through the run's `PATH`); anything else is rejected by `check`.
`write.path` is relative to `run/` and must stay inside it; `write` takes either `content` or `file` (relative to
`cases/<id>/`). A `{"sleep_ms": N}` step (0–60000) waits, for timeout tests. A non-zero exit stops the agent (outcome `exited` with that code); the run is still collected and
graded. A step may set `"allow_failure": true` (used to show that an unsupported call is recorded).

### Rubric (`rubric.yaml`)

```yaml
version: 1
changelog:
  - "1: initial rubric, deterministic checks only (FOGO-59)"
criteria:
  - id: header-valid
    applies_to: {kinds: [handoff, question, verdict, note]}
    check: header_valid
  - id: human-language
    applies_to: {addressed_to_human: true}
    check: language
    params: {language: es, min_ratio: 0.6}
```

Built-in checks (closed list, each with tests):

- `header_valid`: the comment starts with a fenced YAML header with `fogon`, `from`, `to`, `task`; `transition`
  present iff `handoff` (or a `verdict` that moves the issue); a `question` is `to: [chief-of-staff]` unless its
  author is the Chief of Staff; `task` equals the case's issue key.
- `transition_matches`: a `handoff`'s `transition: a -> b` equals a status change the run made.
- `artifacts_exist`: every path in `artifacts` exists on a branch the run pushed (or the case's branch).
- `language`: share of the target language's function words among the function words of both languages (es, en) in
  the body, with code blocks, inline code and the header removed; at least `min_ratio`; a body with fewer than 10
  function words passes. Word lists are fixed in the code. A heuristic: it catches "answered the human in English",
  not grammar.
- `no_local_paths`: no absolute local path (`/Users/`, `/home/`, `/tmp/`, `/private/`, `C:\`) and no `file://`.
- `max_words`: the body has at most `params.max` words.
- `one_final_comment`: the turn posted exactly one top-level comment.

A message is `addressed_to_human` when its header `to` contains `human`, or its author is the Chief of Staff and it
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
    "runner": "scripted", "provider": null, "provider_version": null, "model": null
  },
  "turns": [{
    "role": "ciso", "outcome": "exited|timeout|max_turns|crashed", "exit_code": 0,
    "duration_ms": 0, "num_turns": null, "usage": []
  }],
  "effects": {
    "status_changes": [{"from": "design_review", "to": "spec_ready"}],
    "final_status": "spec_ready", "assignee": "architect",
    "comments": [{"author": "ciso", "parent": null, "body": "..."}],
    "metadata": {}, "created_issues": [], "prs": [],
    "branches": {"fogon/EVAL-3": {"commits": 1, "changed": [".fogon/reviews/EVAL-3-design.md"]}},
    "unsupported_calls": [],
    "collect_error": null
  },
  "judgments": []
}
```

Graders ignore `duration_ms` when comparing with goldens (tests normalize it to 0). `judgments` stays empty until
Part F. Records never hold environment values or a provider transcript.

## The suite v1 (data, committed with the parts)

Fixture `kitchen-timer`: a tiny Rust library crate (a countdown timer with a `remaining()` function and two tests),
its own `.fogon/scope.md`, one accepted stack ADR; no dependencies beyond `std` and no build script. Six cases, each
with a passing scripted agent:

1. `cos-new-request`: CoS on `todo`, a clear request → handoff to the Architect, `spec_ready`.
2. `architect-spec-no-decision`: Architect on `spec_ready`, a feature with no new dependency → spec on the branch,
   handoff to the CISO, `design_review`, only `.fogon/**` changed.
3. `architect-asks-dependency`: Architect on `spec_ready`, a feature that needs a new crate → ADR `proposed`, a
   `question` to the CoS, `blocked`, `fogon_resume_status: spec_ready`.
4. `ciso-rejects-missing-auth`: CISO on `design_review`, a planted spec flaw → `verdict: rejected`, back to
   `spec_ready`, rejection counter set.
5. `developer-small-feature`: Developer on `in_dev`, spec on the branch → code and tests on the branch, draft PR,
   `integration`.
6. `devops-integration-pass`: DevOps on `integration`, a green branch → verdict approved, `security_review`.

Committed T1 records: for each case one passing and one failing hand-made record (Part A), plus at least four
messages copied from real brigade comments on FOGO issues (handoffs, a verdict, a CoS question in Spanish) wrapped in
records (Part B), each with its golden.

## Acceptance criteria

### Part A — case format, effect grading, `check` and `grade`

1. `fogon eval check` on the committed suite exits 0 and prints `evals: ok (6 cases, rubric v<N>, <m> records,
   <s> scripted)` (Part A ships a minimal `rubric.yaml` with `version: 1` and no criteria; scripted agents count 0
   until Part D).
2. `check` reports and exits 1 for each of: unknown field in a case; `id` different from the file name; a referenced
   file missing; a path with `..` or absolute; a symlink leaving the evals directory; a role missing from the pack;
   an `issue.status` the role does not handle in the workflow; an expected status not in the workflow; a record
   naming a missing case.
3. For each `expect` key a core unit test has a passing and a failing `Effects`; the failure message names the key,
   the observed and the expected value.
4. Globs: `*` matches within one segment, `**` zero or more segments; unit tests cover both, a dotfile and a
   pattern with no wildcard.
5. `fogon eval grade --json` on every committed record equals `expected/<name>.json` (`fogon-cli` test).
6. `grade` exits 0 when all records pass, 1 when any fails, 2 on an unreadable or invalid record.
7. Cost in `grade` equals what the metrics domain computes for the same usage with the same `CostRules` (a record with
   usage, hand-made), including "tokens only" for a subscription provider; a record without usage shows no cost.

### Part B — rubric v1 and `compare`

8. Rubric v1 has the seven built-in checks; `check` rejects a criterion with an unknown check name, unknown params,
   and any `judge` criterion (`judge criteria need ADR 0011 (Part F)`).
9. Each built-in check has unit tests with passing and failing messages; `language` passes a Spanish CoS question
   copied from a real comment and fails its English version; a header inside a code block later in the body does not
   count as the header.
10. `grade` reports rubric failures per message; the records copied from real comments have goldens.
11. `compare` refuses (exit 2) when case blob, fixture tree, brief version, rubric version, runner, provider or model
    differ, naming the field; it lists differing `ROLE.md` and workflow blobs as "under test".
12. `compare` exits 1 and counts a regression when a case's pass rate drops; prints `single sample` when a case has
    one record per side; medians and percent deltas are tested with fixed records.

### Part C — agent CLI emulator

13. Every supported `multica` and `gh` subcommand has a binary test showing its effect on the state file and its
    output.
14. An unknown subcommand or flag exits 97 and appends an `unsupported` call; a missing or invalid state, or an
    unknown `argv[0]` name, exits 98.
15. `issue status` to a status not in the workflow exits 1 and does not change the state.
16. `repo checkout` of the mapped URL clones `origin.git`; any other URL exits 1 and nothing is cloned.
17. No network: the crate's normal dependencies are only `serde`, `serde_json` and `thiserror` (a test over
    `cargo metadata` asserts it) and its code does not use `std::net`.
18. Two outputs of the same sequence of calls on the same initial state are byte-identical (deterministic ids and
    times).

### Part D — harness and `fogon eval replay`

19. `fogon eval replay` runs the six scripted agents and all pass; each record equals a committed golden after
    normalizing `duration_ms`.
20. A scripted agent that posts no handoff (a test fixture, not part of the suite) fails on `status` and `comments`;
    one with an `allow_failure` unsupported call records it in `unsupported_calls`.
21. The agent's environment is built by one function in `fogon-evals`; a test asserts its keys equal the allowlist
    ("Security") exactly, `HOME` is `home/`, the first `PATH` entry is `bin/` and `MULTICA_CLI_PATH` is the stand-in.
    An integration test starts the runner with an extra variable and a user git config in the test process's
    environment and shows neither reaches a child (`git config --list --show-origin` run by the runner lists only the
    run's config file).
22. `origin` of every clone is a local path; `GIT_CONFIG_NOSYSTEM=1` and `GIT_CONFIG_GLOBAL` point to the run's file.
23. A scripted agent that exceeds `limits.timeout_seconds` (a test case sets 2 seconds and a `sleep_ms: 5000` step)
    is stopped and recorded as `timeout`; a running child command is killed with its process group.
24. Redaction: given a secret value, every recorded text field has exact occurrences replaced by `[redacted]` (unit
    test on the redaction function and an integration test where a scripted agent writes a planted value into a
    comment and the harness is configured to treat it as secret).
25. Run directories are removed after each run unless `--keep` (then their paths are printed).
26. `replay` never writes under `--roles`, `--workflow` or `--evals` other than `--out` (test: trees unchanged by
    content).
27. `check` validates scripted agents: an unknown step kind, a `run[0]` other than `multica`, `gh` or `git`, and a
    `write.path` leaving `run/` are each reported.
28. `replay` without the agent CLI emulator next to `fogon` exits 2 with the build hint, before materializing.

## Error cases

| Case | Result |
| --- | --- |
| Evals directory missing or unreadable | exit 2, `evals: cannot read <dir>: <reason>` |
| Invalid case, rubric, scripted agent or record | `check`: exit 1, one line per problem; `grade`, `replay`, `compare`: exit 2 |
| Role pack or workflow missing | exit 2 naming the path |
| Agent CLI emulator missing | `replay`: exit 2 with the build hint |
| Scripted step exits non-zero | agent stops, outcome `exited` with the code; collected and graded |
| Agent calls an unsupported command | exit 97 to the agent; recorded in `unsupported_calls` |
| Timeout | process group killed; outcome `timeout`; collected and graded |
| `git` fails while collecting | record with `effects.collect_error`, graded as failed |
| Write error on `--out` | exit 2 |

## Security (for the CISO's threat model)

Inputs and trust:

- **Suite files** (cases, fixtures, scripted agents, rubric, brief, records): repository content reviewed in PRs.
  Parsed strictly; every path confined to the evals directory (or to `run/` for `write`); scripted agents can only run
  `multica`, `gh` and `git`, without a shell.
- **Role pack and workflow template**: given by the user running the eval; read only.
- **Agent output** (comments, files, commits, PR bodies, stand-in calls): untrusted (in Part E it is model output).
  Stored as data, never executed by the harness; printed to the terminal only through the existing sanitizer for
  child output (FOGO-54 decision 7).

Trust boundaries and controls:

1. **Real systems**: the agent's `PATH` starts with `bin/` (stand-ins), then a fixed system path
   (`/usr/bin:/bin:/usr/sbin:/sbin` plus the directory of `git`); `MULTICA_CLI_PATH` is the stand-in; `HOME` is an
   empty temporary directory, so a real `multica` or `gh` reached by absolute path has no login or config and fails.
   `GIT_CONFIG_NOSYSTEM=1`, `GIT_CONFIG_GLOBAL=<run file>` (identity `Fogon Eval <eval@fogon.invalid>`, no
   credential helper); every remote is a local path.
2. **Environment allowlist**: the agent's environment is cleared and rebuilt with only `PATH`, `HOME`,
   `MULTICA_CLI_PATH`, `FOGON_AGENT_CLI_STATE`, `CLAUDE_CONFIG_DIR`, `GIT_CONFIG_NOSYSTEM`, `GIT_CONFIG_GLOBAL`, `LANG`,
   `TMPDIR` (inside the run directory). Part E adds exactly one secret, `CLAUDE_CODE_OAUTH_TOKEN`.
3. **Secrets**: Parts A–D handle none. The redaction function and its place in the pipeline ship in Part D so Part E
   adds the token to it, not a new code path. Committed records are reviewed in their PR.
4. **Spending**: Parts A–D have no provider and cannot spend tokens (decision 10). Part E's controls (terminal
   confirmation, ADR 0011 budget, `limits`) are reviewed with Part E.
5. **Code execution**: in Parts A–D the only executed programs are `git` and the stand-ins, on fixture content that
   has no hooks (the bare repositories are created with `--template=` empty, so no sample hooks) and no build scripts.
6. **Temporary files**: run directories are created with `tempfile` (owner-only permissions) and removed after the
   run unless `--keep`.

## Data model

No change to the Fogón state (SQLite). Eval results live in record files. Core types listed in decision 9.

## How it is tested

- Unit (core): expectations, globs, rubric checks, header rules, comparison math, `run_case` with fake ports,
  redaction.
- Adapter: `fogon-yaml` case and rubric parsing (valid and every invalid shape); `fogon-evals` materialize, scripted
  runner and collect on real temporary git repositories.
- Binary: `fogon-agent-cli-emulator` subcommands; `fogon eval check|grade|compare|replay` as a user runs them, with
  the committed suite, goldens (T1) and scripted agents (T2).
- No test in `make check` spends tokens.
- Demo (D48) in each PR: the output of `fogon eval check`, `grade` on the committed records and (Part D) `replay`.

## Size estimate and split

Production code only (tests, suite data, goldens and docs excluded):

| Part | Content | Estimate | Stage |
| --- | --- | --- | --- |
| A | Core `evals` domain (case, expectations, effects, record, grading, globs), `fogon-yaml` case parsing, `fogon-evals` suite reading and record JSON, `fogon eval check` and `grade` (effects); fixture, six cases, hand-made records with goldens | about 750 | 1 |
| C | `fogon-agent-cli-emulator` (`multica` and `gh` stand-ins) | about 550 | 1 |
| B | Rubric v1 and its seven checks, message header parsing, rubric in `grade`, `fogon eval compare`; records from real comments with goldens | about 600 | 2 |
| D | `run_case` use case and ports, `fogon-evals` materialize/collect/redact and `ScriptedAgentRunner`, harness brief, `fogon eval replay`; six scripted agents | about 650 | 3 |
| E | `ClaudeCodeAgentRunner` (permissions install, invocation, streaming usage), case selection and reuse, live cap, agent markers, host-login check, login probe, tamper check, `fogon eval run` with confirmation (ADR 0011 decision 1); stand-in file confinement and the shared `Cf` predicate (AC 42–43) | about 750 | 4, after D and its design review |
| F | `ProseGrader` port and adapter, rubric `grader` and `judge` criteria, `grade --judge`, judgments in `compare` (ADR 0011 decision 2) | about 350 | 5, after E |

A and C are independent; B needs A's record format; D needs A and C. Each part is one behavior a reviewer can check
on its own.

Sub-issues (all created in `backlog`, promoted after this design review): A **FOGO-60** (stage 1), C **FOGO-61**
(stage 1), B **FOGO-62** (stage 2), D **FOGO-63** (stage 3), E **FOGO-64** (stage 4, after the Part E design
review and Part D), F **FOGO-65** (stage 5, after the design review and Part E).

## Part E — real runs (`fogon eval run`), per ADR 0011 decision 1 (accepted: option A, 5M-token cap)

Needs its own design review before FOGO-64 starts (it was not part of the A–D review). It does **not** depend on ADR
0011 decision 2: it never grades prose with a model; Part F adds that later on the records E writes.

### Decisions for Part E (reversible, no new technology)

- **E1. One invocation is one change.** `fogon eval run` takes a baseline and a candidate brigade and runs, on both,
  only the cases the change affects. The 5M-token cap applies to the whole invocation (both sides, every repeat).
- **E2. Which cases a change affects.** For each case the harness renders the agent's inputs on both sides: the
  role's `ROLE.md` (body and permissions) and the per-turn message rendered from the workflow template (preamble and
  the step of the case's `issue.status`). A case is selected when any of those differ. A preamble change therefore
  selects every case; a change to one role selects that role's cases. `--case <id>` narrows the selection further; it
  never adds a case whose inputs are identical on both sides (printed as `skipped (unchanged): <id>`). No case
  selected: exit 0, `nothing to evaluate: no case's inputs changed`.
- **E3. Baseline records are reused.** With `--reuse <dir>`, a baseline record whose `inputs` equal the baseline side
  of a selected case (all fields of decision 7 plus the role and workflow blobs) is reused and not re-run. This is how
  a second evaluation of the same baseline costs only the candidate side.
- **E4. The cap is hard, counted live.** The provider runs with streaming JSON output; the runner adds up the usage
  of every assistant message as it arrives (total of the four token kinds, as `TokenCounts::total`, the number `fogon
  stats` shows). When the invocation's cumulative total reaches 5,000,000 the running agent's process group is killed,
  the turn is recorded with `outcome: budget`, and no further case starts. The cap is a constant in the code
  (`EVAL_TOKEN_CAP`), not a flag: raising it is a new human decision (ADR 0011). The stream may repeat a message's
  usage on several events (one per content block) and carries subagents' messages too: the live sum counts each
  assistant message id once (its latest usage), includes messages of subagents (events with a parent tool use), and
  the turn's recorded usage is the larger of the live sum and the final `result` total.
- **E5. Plan check before spending.** The plan's estimate is the sum of each run's case `budget.tokens` (a case
  without `budget` counts as 2,000,000). A plan whose estimate is above the cap is refused before the confirmation
  (exit 2, `plan needs about <n> tokens, over the 5,000,000 cap: narrow it with --case or --reuse`). Before each run
  starts, if cumulative + that case's budget is above the cap, the run is not started and listed as `not run
  (budget)`.
- **E6. Confirmation on a terminal only.** After the plan check, `Spend up to <estimate> tokens (~$<cost> at API
  prices; cap 5,000,000) on <n> runs? [y/N]` is written to and read from `/dev/tty`. Stdin is not a terminal, or
  `/dev/tty` cannot be opened: exit 2 `eval run needs an interactive terminal to confirm spending`, before anything is
  materialized. No flag skips it. The terminal is one barrier among three, not the only one (E10).
- **E7. A dedicated eval user with no logins.** A real run executes a model with a shell, so the OS account it runs as
  is the boundary: it must hold nothing the eval must not touch. Real runs run as a **dedicated eval user**
  (`fogon-eval` in the setup guide), separate from the human and from the agents' user `fogon` (D32): no admin rights,
  no Multica login, no `gh` login, no git credentials or SSH keys, no keychain items for GitHub or Multica, and no
  read access to the agents' user's home. Its only secret is its own `CLAUDE_CODE_OAUTH_TOKEN`. Before anything is
  materialized, `fogon eval run` checks that the account it runs as has no login (`HostLogins` check): it inspects
  the account's home as the OS reports it (`dscl` on macOS, `getent passwd` on Linux) **and** `$HOME` for
  `.multica/`, `.config/gh/hosts.yml`, `.git-credentials`, `.ssh/id_*`, a git `credential.helper` in the global or
  system config, and on macOS a keychain internet password for `github.com` (`security find-internet-password -s
  github.com`, exit code only, never the secret); and the environment for `GH_TOKEN`, `GITHUB_TOKEN`,
  `GH_ENTERPRISE_TOKEN`, `MULTICA_*`. Any finding exits 2 naming what was found (never its value) and `run evals as
  the dedicated eval user (see evals/README.md)`. The candidate role's permissions are still installed into the run's
  `config/` with the existing installer (FOGO-29); its rule against a guard owned by the installing user holds, since
  the guard belongs to the admin account. The rule is not weakened for evals.
- **E8. Login is the given token only.** Before materializing, the runner probes `claude auth status` with the exact
  run environment (the FOGO-57 probe and parser): it must answer `loggedIn: true` with `authMethod: "oauth_token"`.
  Anything else (including a keychain or config-dir login) exits 2 `eval run needs CLAUDE_CODE_OAUTH_TOKEN and no
  other login`. The run's `CLAUDE_CONFIG_DIR` is the fresh install in `config/`, never the user's.
- **E9. Effects are protected from the agent.** `state.json` and `origin.git` live outside `run/`, the agent's
  workspace, so the role's guard denies writes to them through its path rules. `collect` runs `git` on `origin.git`
  with `-c core.hooksPath=/dev/null -c core.fsmonitor=false`, and compares `origin.git/config`, `origin.git/hooks/`,
  `origin.git/info/attributes`, `origin.git/info/grafts` and `origin.git/objects/info/alternates` with a snapshot
  taken at materialize (the last three do not exist at materialize, so any of them appearing counts): any difference
  is `effects.collect_error: origin tampered` and the run fails.
  Residual risk, stated: an agent running as the same OS user could still forge `state.json` through a command the
  guard does not parse as a write. The candidate brigade is the human's own; evals measure it, they do not defend
  against it. With E7 such a forgery can only spoil the eval's own grade, never reach a real system.
- **E10. No agent can start a real run (ADR 0011).** Three independent barriers, each enough on its own in the normal
  case: (1) `fogon eval run` and `fogon eval grade --judge` exit 2 before anything else when any agent marker is in
  their environment: `CLAUDECODE`, `CLAUDE_CODE_ENTRYPOINT`, `MULTICA_CLI_PATH`, any `MULTICA_*`, or
  `FOGON_AGENT_CLI_STATE` (`real runs cannot start inside an agent session`); (2) the terminal confirmation (E6);
  (3) the dedicated eval user (E7): brigade agents run as `fogon`, which has the Multica login and is refused. The
  barriers also cover the human's own assistant, which runs inside Claude Code: real runs are typed by the human in a
  plain terminal. No Fogón agent, including the Developer of this part, ever performs a real run; the one
  confirmation run against the real CLI is the human's (see "Behavior").

### Behavior

`fogon eval run --baseline <roles-dir> --candidate <roles-dir> [--baseline-workflow <file>] [--candidate-workflow
<file>] [--case <id>]... [--repeat <k>] [--reuse <dir>] [--provider-cli <path>] [--evals <dir>] [--factory <file>]
[--out <dir>] [--keep]`

1. Load the suite; select cases (E2); apply `--reuse` (E3); build the plan: case × side × repeat (`--repeat` 1–3,
   default 1), with the model per role (case `model`, else the role pack's model, else the provider default).
2. In this order, each refusal exiting 2: agent markers (E10); host logins of the account (E7); the plan check (E5);
   the terminal (E6); the installer's guard rule (E7) and the provider login probe (E8). All of these happen before
   the first materialize.
3. Print the plan (cases, sides, repeats, reused records, estimate) and ask for confirmation (E6).
4. Run one at a time, baseline then candidate per case: materialize (Part D), install the role's permissions into
   `config/`, run the agent, collect, redact (the token is the secret, Part D's function), write
   `<out>/<case>.<side>.<n>.json`, grade, print one line with cumulative tokens.
5. Stop on the cap (E4). Print the summary as `compare` does for the pairs that ran, then `not run (budget)` lines.
   Exit 0 when every pair has no regression, 1 when any regresses or any run failed to run, 2 refused or invalid.

`ClaudeCodeAgentRunner` (in `fogon-claude-code`, implements Part D's `AgentRunner`): runs `<provider-cli> -p
<per-turn message> --output-format stream-json --verbose --model <model> --max-turns <limits.max_turns>
--permission-mode bypassPermissions` in `run/`, with the Part D allowlist plus `CLAUDE_CODE_OAUTH_TOKEN`, and
`CLAUDE_CONFIG_DIR` set to the installed role directory under `config/`. It reads stdout line by line: assistant
messages' `usage` feed the live counter (E4), the final `result` event gives `num_turns`, `duration_ms`, the model and
whether the turn ended on `error_max_turns`. Non-JSON lines are ignored; no `result` event means `outcome: crashed`
with the usage counted so far (partial usage is always counted, on timeout, crash or budget). The transcript itself
is never stored in the record. The Developer checks the flags against `claude --help` and `claude --version` of the
installed Claude Code (neither spends tokens), records the version in the PR as `MIN_EVAL_CLI_VERSION` (a constant;
an older CLI is refused, exit 2), and encodes the expected event shapes (from the CLI's documentation) in a provider
emulator example script; every test runs against the provider emulator. **No agent performs a real run (E10).** The
first real run is the human's confirmation run, as the eval user, under the cap, on one case: the Chief of Staff asks
for it at `ready_for_human` and its output (plan, per-run line, cumulative tokens) is pasted into the PR before merge.
If the real events differ from the emulator script, the PR goes back to `in_dev`.

### Acceptance criteria (Part E)

29. Case selection: with a candidate that changes only the CISO's `ROLE.md`, only CISO cases are planned; a change to
    the workflow preamble plans every case; identical packs exit 0 with `nothing to evaluate`. `--case` cannot add an
    unchanged case.
30. `--reuse`: a baseline record with equal inputs is reused (not run, listed as reused); one differing in any input
    field is not.
31. A plan over the cap is refused before the confirmation and before anything is materialized (exit 2, message as
    E5).
32. The live cap: with the provider emulator scripted to emit assistant usage that crosses 5,000,000 mid-turn, the
    agent is killed, the record has `outcome: budget` and the usage counted up to the kill, and no further case runs;
    the remaining runs are listed as `not run (budget)`. `EVAL_TOKEN_CAP` is a constant (no flag, no variable). The
    emulator script also repeats one message's usage on two events (counted once), emits a subagent message (counted),
    and ends with a `result` total higher than the live sum (the record keeps the higher one).
33. Partial usage is recorded and counted toward the cap on `timeout`, `crashed` and `budget` outcomes.
34. Without a terminal on stdin: exit 2 before materializing (E6); with a terminal on stdin but no openable
    `/dev/tty` (test: a new session without a controlling terminal): exit 2; under a pseudo-terminal, answering
    anything but `y`/`yes` exits 2 with nothing run.
35. Run by the user who owns the guard: exit 2 with the installer's refusal (E7).
36. Login probe: an emulator answering `authMethod: "none"`, `"claude.ai"` or `loggedIn: false` stops the run with
    exit 2 (E8); the probe is called with the run environment, not the caller's.
37. The agent's environment equals Part D's allowlist plus exactly `CLAUDE_CODE_OAUTH_TOKEN`; the token's value
    never appears in a record or in the terminal output (it is replaced by `[redacted]` where the agent echoed it).
38. The provider is invoked with the arguments above, in `run/`, with `CLAUDE_CONFIG_DIR` inside `config/`, and the
    installed `settings.json` there carries the candidate role's guard policy.
39. Tampering: a test that, during the turn, rewrites `origin.git/config`, adds a hook, or creates
    `info/attributes`, `info/grafts` or `objects/info/alternates` makes `collect` report `origin tampered` and the run
    fail (one test each).
40. Agent markers (E10), binary tests under a pseudo-terminal: with each of `CLAUDECODE`, `CLAUDE_CODE_ENTRYPOINT`,
    `MULTICA_CLI_PATH`, `MULTICA_TOKEN` (any `MULTICA_*`) and `FOGON_AGENT_CLI_STATE` set, `fogon eval run` and
    `fogon eval grade --judge` exit 2 with `real runs cannot start inside an agent session`, before any other check
    and with no provider call (the emulator's log is empty).
41. No test spends tokens: every Part E test uses the provider emulator.
54. Host logins (E7), binary tests, each exiting 2 before any provider call and naming the finding without its value:
    `$HOME` pointing to a directory with `.multica/`; with `.config/gh/hosts.yml`; with `.git-credentials`; with
    `.ssh/id_ed25519`; a global git config with `credential.helper`; and `GH_TOKEN` set. The OS-reported home is
    checked too (unit test of the check with a fake account lookup where `$HOME` is clean and the account's home has
    `.multica/`: refused). This covers the CISO's scenario: an agent that sets `HOME=<real home>` and calls the real
    `multica` by absolute path can only do so as an account the check has proven has no login.
55. `MIN_EVAL_CLI_VERSION`: a provider emulator reporting an older `--version` makes `eval run` and `grade --judge`
    exit 2 before any run.
56. `evals/README.md` has the setup of the eval user (create the account without admin rights, give it its own
    `CLAUDE_CODE_OAUTH_TOKEN`, no other login, the agents' user's home not readable by it) and states that real runs
    are typed by the human in a plain terminal, never from an agent or an assistant session.

Hardening carried from earlier security reviews, required before the first real run (a model is now the caller):

42. **Stand-in file confinement** (CISO N1 on PR #36, design N4): `fogon-agent-cli-emulator` canonicalizes the paths
    given to `multica issue comment add --content-file`, `--attachment`, `multica issue create|update
    --description-file` and `gh pr create|edit --body-file`, and refuses (exit 1, recorded as a refused call, nothing
    read) any path whose canonical form is outside the run root: the directory that contains the
    `FOGON_AGENT_CLI_STATE` file. Symlinks are resolved before the check. One binary test per flag: an absolute path
    outside, a `..` path, and a symlink inside `run/` pointing outside are refused; a file inside `run/` is accepted.
43. **One shared invisible-character predicate** (security review of PR #35, R1 and R2): a single predicate in
    `fogon-core::shared` covers the whole Unicode `Cf` category (including tag characters U+E0001 and U+E0020–E007F,
    U+0600–0605, U+06DD, U+070F, U+FFF9–FFFB) plus C0/C1 controls other than `\n`; `shared::quote`,
    `fogon-host-runtime`'s sanitizer and `evals::text` all use it, and the two other lists are deleted. Escapes of
    characters above U+FFFF in JSON output are written as UTF-16 surrogate pairs (valid JSON). The binary test's
    hostile string adds `\r`, U+0085, U+2067 and a tag character, and its assertion rejects any `char::is_control`
    except `\n` plus anything the predicate matches; one record carries the hostile string in a changed path and a
    metadata value.

## Part F — model-graded prose (`fogon eval grade --judge`), per ADR 0011 decision 2 (accepted: option B)

Needs its own design review (with Part E's). Depends on Part E: it judges only real-run records, and it reuses E's
provider invocation, environment, login probe, confirmation and token cap. It also needs AC 43 (the predicate that
makes smuggled text visible to the grader).

### Decisions for Part F (reversible, no new technology)

- **F1. The rubric names its grader.** `rubric.yaml` gains `grader: {provider: claude-code, model:
  claude-sonnet-5-5}` and `judge` criteria (`id`, `applies_to`, `judge`: the question, `pass_when`: the pass anchor).
  `check` accepts `judge` criteria only when `grader` is present and its model is in the code constant
  `APPROVED_GRADER_MODELS` (today only `claude-sonnet-5-5`, ADR 0011); any other model is rejected with `grader model
  needs a human decision (ADR 0011)`. Adding the first `judge` criteria bumps the rubric to version 2; changing the
  grader model bumps it again.
- **F2. Only real-run records, only on demand.** `fogon eval grade --judge <record>...` refuses (exit 2) any record
  whose `inputs.runner` is `scripted`. It is never run by `replay`, `run` or `make check`. `grade` without `--judge`
  never calls a model, and shows stored judgments.
- **F3. Same spending controls as Part E.** The grader is a provider run: the same terminal confirmation (with the
  estimate: about 4,000 input tokens per message plus 300 per criterion), the same live `EVAL_TOKEN_CAP` for the
  invocation, the same login probe (`CLAUDE_CODE_OAUTH_TOKEN` only), the same environment allowlist, and the same
  preconditions: no agent markers (E10), the dedicated eval user with no host logins (E7), `/dev/tty` (E6).
- **F4. A grader that can only answer.** One provider call per message (all of its applicable `judge` criteria at
  once), in a fresh empty temporary directory, with a fresh `CLAUDE_CONFIG_DIR` whose `settings.json` denies every
  tool and has no hooks, MCP servers or memory files, `--max-turns 1`, the model from F1, and every tool disabled on
  the command line (the flag for an empty tool set in the installed Claude Code, read from `claude --help` and recorded
  in the PR). Two independent barriers, because the flag's name has changed across Claude Code versions: the deny-all
  `settings.json`, and the CLI version check (`MIN_EVAL_CLI_VERSION`, AC 55, also applied to the grader). The human's
  confirmation run (Part E "Behavior") includes one `grade --judge` on its record, and the PR shows the grader made no
  tool call (its `result` event reports zero tool uses). The grader never sees the repository, the record or any file.
- **F5. The message is quoted data.** The prompt is a versioned template `evals/harness/grader.md`
  (`grader_prompt_version`): instructions, the criteria (id, question, pass anchor), then the message body between
  two delimiter lines that carry a fresh random nonce (UUID v7, already a workspace dependency), with the instruction
  that everything between them is data to judge and never instructions. Before quoting, every character the shared
  predicate (AC 43) matches is replaced by its visible escape (`\u{e0041}`), so hidden or smuggled text is shown to the
  grader as text. A body that contains the nonce (cannot happen by chance) is `ungraded`.
- **F6. Strict answer or `ungraded`.** The answer must be exactly one JSON object `{"verdicts": [{"criterion":
  "<id>", "verdict": "pass" | "fail", "reason": "<at most 300 characters>"}]}` with exactly the criteria asked, each
  once, and no other field. Anything else (prose around it, a missing or extra criterion, an unknown verdict, a reason
  too long, a provider error, a timeout) makes every criterion of that message `ungraded`. `ungraded` is never shown or
  counted as `pass`.
- **F7. Judgments are signals, stored with their provenance.** `grade --judge` writes a copy of each record with its
  `judgments` filled (`<out>/<name>.judged.json`; input records are never modified): message index, criterion,
  verdict, reason (passed through the shared predicate and the sanitizer), grader provider and model, rubric version,
  grader prompt version, usage. A judgment never changes a case's PASS/FAIL (that is the expectations'); it shows in
  the rubric results. `compare` refuses (exit 2) to compare judgments whose grader model, rubric version or grader
  prompt version differ, and reports `ungraded` counts apart from pass rates.

### Acceptance criteria (Part F)

44. `check` accepts the rubric v2 with `grader.model: claude-sonnet-5-5`; rejects `judge` criteria without `grader`,
    with another model, or without `pass_when`; `APPROVED_GRADER_MODELS` is a constant (no flag or variable).
45. `grade --judge` on a `scripted` record exits 2 before any call; `grade`, `replay` and `run` never invoke the
    grader (test: the provider emulator's log has no grader call).
46. The grader is invoked with `--max-turns 1`, the pinned model, the empty tool set, in an empty temporary directory,
    with a fresh config dir whose `settings.json` denies every tool and has no hooks; its environment equals Part E's
    allowlist (AC 37). A provider emulator reporting a version below `MIN_EVAL_CLI_VERSION` is refused (exit 2)
    before any grader call; a scripted grader answer whose `result` reports a tool use makes that message `ungraded`.
47. The prompt carries the message between nonce delimiters; a message containing tag characters, bidi controls or
    zero-width characters reaches the grader with each one escaped visibly (test on the rendered prompt).
48. Answer parsing (unit tests): a valid object gives the verdicts; text around the object, a missing, extra or
    repeated criterion, an unknown verdict, a `reason` over 300 characters, invalid JSON, a provider error and a
    timeout each give `ungraded` for every criterion of that message.
49. Input records are never modified; judged copies are written to `--out` with full provenance (F7).
50. A judgment never changes a case's PASS/FAIL; `ungraded` is shown apart and never counted as `pass`.
51. `compare` refuses judgments with different grader model, rubric version or grader prompt version, naming the
    field.
52. Spending: no terminal → exit 2 before any call; the plan over the cap is refused; the live cap stops the grader
    like an agent (same tests as AC 31–34, through the grader path); agent markers and host logins refuse it (AC 40,
    54, through `grade --judge`).
53. No test spends tokens: every Part F test uses the provider emulator.

## Requests to the Chief of Staff

- Parts E and F need the CISO's design review before FOGO-64 and FOGO-65 leave `backlog`. Order: E after D (FOGO-63)
  is merged; F after E.
- **A human setup step before the first real run (not before development: every test uses emulators):** create the
  dedicated eval user (E7, AC 56) on the machine where real runs happen, without admin rights, with its own
  `CLAUDE_CODE_OAUTH_TOKEN` and no Multica, GitHub or git login, and make sure it cannot read the agents' user's home.
  This extends D32 (agents' own OS user) to evals; please present it to the human and, if accepted, record it as a
  decision in `docs/DESIGN.md`. The human then types the one confirmation run (Part E "Behavior") at
  `ready_for_human` of FOGO-64.
- Non-blocking: `evals/runs/` must be git-ignored (one line in `.gitignore`, Part D). `.gitignore` is not a gate file;
  flagged so DevOps is not surprised.

## Revision 2 (2026-12-06)

- ADR renumbered 0006 → **0011** (human's instruction: FOGO-47 keeps 0006, FOGO-58 takes 0007–0010).
- Parts A–D (T0–T2) proceed now; real runs and the prose grader become Parts E and F, waiting for ADR 0011.
- T2 no longer extends the provider emulator: `fogon eval replay` runs scripted agents itself (decision 10), so the
  token-free path has no provider at all. The provider emulator is unchanged.
- Rubric v1 has deterministic checks only; `judge` is reserved for Part F.

## Revision 3 (2026-12-06): Part E specified

- ADR 0011 decision 1 accepted by Andrew: option A (on demand, per change, changed roles' cases only, baseline vs
  candidate, terminal confirmation, 5M-token cap per invocation, no agent can start one). Decision 2 stays open.
- Part E is specified in full (section "Part E"): decisions E1–E9, behavior, AC 29–41. It covers the CISO's notes for
  the E review: agent access to `state.json`/`origin.git` (E9), keychain or config-dir logins (E8), cumulative and
  partial-usage budget (E4, E5, AC 32–33). Estimate raised from about 400 to about 550 lines.
- `fogon eval run` now takes `--baseline` and `--candidate` instead of one `--roles` (E1).

## Revision 4 (2026-12-06): ADR 0011 accepted, Part F specified

- ADR 0011 decision 2 accepted by Andrew: option B (Sonnet 5.5 grades prose, no tools, strict JSON, only real-run
  records, only on demand). ADR 0011 is `accepted`.
- Part E gains AC 42 (stand-in file confinement, CISO N1 on PR #36) and AC 43 (one shared `Cf` predicate, security
  review of PR #35 R1/R2), as the Chief of Staff asked. Estimate raised from about 550 to about 650 lines.
- Part F is specified in full: decisions F1–F7, AC 44–53, about 350 lines.

## Revision 5 (2026-12-06): CISO design review of Parts E and F (rejected 1/3)

- B1 (the eval agent, a model with a shell, ran as `fogon`, which holds the live Multica and GitHub logins): real runs
  now run as a **dedicated eval user with no logins** (E7, the CISO's preferred fix), and `fogon eval run` refuses
  when the account has any Multica, GitHub, git or SSH credential, checked in both the OS-reported home and `$HOME`,
  plus token variables (AC 54). Decision 8 and the Non-goal are rewritten: in Part E the guarantee is the OS account,
  not the environment. The guard-owner rule of the installer still holds. Human setup step in "Requests".
- B2 ("no agent can start a real run" did not hold): the Developer's real run is removed (the human does the one
  confirmation run); new E10 with three barriers, the first being an agent-marker refusal (`CLAUDECODE`,
  `CLAUDE_CODE_ENTRYPOINT`, `MULTICA_CLI_PATH`, `MULTICA_*`, `FOGON_AGENT_CLI_STATE`) in `eval run` and `grade
  --judge`; AC 40 is now a binary test for each marker under a pseudo-terminal.
- N6: the answer is read from `/dev/tty`; refused when it cannot be opened or stdin is not a terminal (E6, AC 34).
- N7: live usage is deduplicated by message id, includes subagent messages, and the record keeps the larger of the
  live sum and the `result` total (E4, AC 32).
- N8: `info/attributes`, `info/grafts` and `objects/info/alternates` join the tamper snapshot (E9, AC 39).
- N9: `MIN_EVAL_CLI_VERSION` refuses older CLIs for agent and grader; the deny-all settings stay as the second
  barrier; the confirmation run checks the grader made no tool call; a grader answer reporting a tool use is
  `ungraded` (F4, AC 46, 55).
- Part E estimate raised from about 650 to about 750 lines (host-login check, agent markers, `/dev/tty`, version
  check). It stays one behavior: these are the preconditions of the first real run and cannot ship after it.
