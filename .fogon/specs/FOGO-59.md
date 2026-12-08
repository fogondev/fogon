# FOGO-59: Brigade evals — cases graded by effects and a versioned rubric (D48)

Status: revision 9 (2026-12-06). Parts A–D, E1, E2 and E3a are built and merged. ADRs 0011 and 0014 are accepted.
D55 (Andrew) moves real runs into a Docker container: **Part E is redesigned and split into E1–E3** (ADR 0014: the
eval image and network egress). Revision 8 splits E3 into E3a and E3b for size, and revision 9 splits E3b into E3b-1,
E3b-2 and E3b-3. E1 (hardening, AC 42–43) does not depend on the container. Part F changes only to run its grader in
the same container. See "Revision 2" to "Revision 9" at the end.
New dependencies: none in Fogón's binaries (the Docker adapter uses `std::process`). Revision 9 turns on tokio's
`signal` feature in `fogon-cli`; it adds no package to `Cargo.lock` (see `eval run` step 1b). The eval image adds a
pinned base image and a pinned Claude Code build, chosen by the human (ADR 0014).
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
  in Part E enforced by the eval container, E7 and E12).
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
by absolute path; there the guarantee comes from isolation, not the environment: the agent runs in a container that
sees only the case's run directory, with no home, credential, host socket or Docker socket (D55, E7, E12). Details in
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
- `issue metadata get <id> --key K [--output json|table]` and `issue metadata list <id> [--output json|table]`
  (added by FOGO-84; output, typing and the missing-key error as the real CLI prints them, `.fogon/specs/FOGO-142.md`)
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
| E1 | Stand-in file confinement and the shared `Cf` predicate (AC 42–43) | about 200 | 4 |
| E2 | The eval container: Dockerfile, image tag, `fogon-docker` adapter (status, build, image), `CredentialKey::eval_provider`, `fogon eval setup`, `container-turn` preflight and permissions install, doctor's eval lines (AC 57–64) | about 600 | 5, after design review |
| E3a | `run_real` core: selection and reuse, plan and cap check, live cap over `StreamEvent`, kill, refused/timeout/budget outcomes, `fogon-docker` run with a line callback and `kill`; fake engine and provider (AC 29–33, 36, 37 fake-engine part, 41, 66) | about 530 | 6, after E2 |
| E3b-1 | Hardening of the merged core and preflight, no entry point: kill escalation (S1), bounded id set (S2), saturating plan and `check` limits (S3, S5), image in `Inputs` (S4), disk poll (S5), mount types, run-root characters, OS user (R1–R3), in-container `CapBnd`, `docker-init`, interfaces and `ANTHROPIC_*` checks (AC 41, 68–75) | about 420 | 7, after E3a |
| E3b-2 | Claude Code `AgentProvider` (turn argv, login probe, stream parsing, provider emulator script) and the container workspace: `/eval` layout, permissions in `config/`, environment mapping, image id, redaction, tamper check including `config/`, `claude` denied in Bash (AC 38, 39, 41, 76, 77) | about 500 | 8, after E3b-1 |
| E3b-3 | `fogon eval run` command: arguments, precondition order, leftover containers, `/dev/tty` confirmation, plan and run lines, summary, exit codes, agent markers, `MIN_EVAL_CLI_VERSION`, run id, SIGINT/SIGTERM, argv allow-list through the wiring (AC 34, 37 CLI part, 40, 41, 55, 65, 67, 78, 79) | about 420 | 9, after E3b-2 |
| F | `ProseGrader` port and adapter, rubric `grader` and `judge` criteria, `grade --judge`, judgments in `compare` (ADR 0011 decision 2), in the eval container | about 350 | 10, after E3b-3 |

A and C are independent; B needs A's record format; D needs A and C. Each part is one behavior a reviewer can check
on its own.

Sub-issues (all created in `backlog`, promoted after this design review): A **FOGO-60** (stage 1), C **FOGO-61**
(stage 1), B **FOGO-62** (stage 2), D **FOGO-63** (stage 3), E1 **FOGO-64** (stage 4), E2 **FOGO-72** (stage 5),
E3a **FOGO-73** (stage 6), E3b-1 **FOGO-82** (stage 7), E3b-2 **FOGO-83** (stage 8), E3b-3 **FOGO-84** (stage 9),
F **FOGO-65** (stage 10).

## Part E — real runs (`fogon eval run`) in a container, per ADR 0011 decision 1 and D55

Revision 6 (D55): real runs execute the agent in a Docker container instead of as a dedicated OS user. Part E
depends on ADR 0014 (accepted: the image's base and how Claude Code gets into it, and network egress) and needs
its design review again. It is split in three parts for size (see "Size estimate and split"):

- **E1 (FOGO-64): hardening that precedes any real run.** AC 42–43, unchanged and already approved in revision 5.
  Does not depend on ADR 0014 or the container.
- **E2: the eval container.** The image, `fogon eval setup`, `fogon doctor`'s eval lines, the in-container preflight.
- **E3: `fogon eval run`.** Selection, plan, confirmation, the live cap, the container runner, collection. Split in
  revision 8 for size: **E3a** (FOGO-73) is the `run_real` core with fakes (selection, reuse, plan, live cap, kill,
  outcomes); **E3b** is the command around it. Revision 9 splits E3b in three, in this order:
  - **E3b-1** (FOGO-82): hardening of the merged core and preflight (the carried security findings);
  - **E3b-2** (FOGO-83): the Claude Code provider and the container workspace with its tamper check;
  - **E3b-3** (FOGO-84): the `fogon eval run` command (confirmation, agent markers, version check, signals).

  Only E3b-3 adds an entry point, so nothing can spend before the hardening and the workspace are merged.

### Decisions for Part E (reversible unless marked ADR 0014)

- **E1. One invocation is one change.** `fogon eval run` takes a baseline and a candidate brigade and runs, on both,
  only the cases the change affects. The 5M-token cap applies to the whole invocation (both sides, every repeat).
- **E2. Which cases a change affects.** For each case the harness renders the agent's inputs on both sides: the
  role's `ROLE.md` (body and permissions) and the per-turn message rendered from the workflow template (preamble and
  the step of the case's `issue.status`). A case is selected when any of those differ. A preamble change therefore
  selects every case; a change to one role selects that role's cases. `--case <id>` narrows the selection further; it
  never adds a case whose inputs are identical on both sides (printed as `skipped (unchanged): <id>`). No case
  selected: exit 0, `nothing to evaluate: no case's inputs changed`.
- **E3. Baseline records are reused.** With `--reuse <dir>`, a baseline record whose `inputs` equal the baseline side
  of a selected case (all fields of decision 7, the role and workflow blobs, and the image id) is reused and not
  re-run. Revision 9 (CISO S4): the image id is a dedicated `Inputs` field (`image`), never folded into another field;
  a record without it is never reused.
- **E4. The cap is hard, counted live.** The agent's streaming JSON output passes through `docker run`'s stdout; the
  runner adds up the usage of every assistant message as it arrives (total of the four token kinds, as
  `TokenCounts::total`). When the invocation's cumulative total reaches 5,000,000 the container is killed (`docker
  kill <name>`, then the `docker` client process), the turn is recorded with `outcome: budget`, and no further case
  starts. The cap is a constant (`EVAL_TOKEN_CAP`), not a flag: raising it is a new human decision (ADR 0011). Each
  assistant message id counts once (its latest usage); subagents' messages count; the turn's recorded usage is the
  larger of the live sum and the final `result` total. Revision 9:
  - **Kill escalation (CISO S1).** After a stop decision (cap, timeout, disk, line bound), the runner retries `docker
    kill <name>` every 5 seconds until `run` returns. After a 15-second grace, it sends SIGTERM to the `docker` client
    child (forwarded to the container by `--sig-proxy`), then SIGKILL 5 seconds later. The `fogon-docker` adapter owns
    a cancel handle for that child.
  - **Bounded id set (CISO S2).** A usage line whose message id is longer than 128 bytes counts as unparsed. Past
    100,000 distinct ids in one turn, the container is killed with `outcome: crashed`. The Claude Code provider also
    treats an id that does not match its format (`msg_` followed by ASCII alphanumerics, `_` or `-`) as unparsed.
  - **Disk (CISO S5).** Besides the check on each line, the watchdog polls the run root's size every 5 seconds, so a
    silent container that writes is killed at the 2 GiB limit, not only at the timeout.
  - **What the cap does not see (N12, stated).** The cap bounds the agent's own Claude Code session, the stream
    `docker run` prints. A process the agent starts inside the container (another `claude -p`, a raw HTTPS call with
    the token it inherits) is bounded only by the turn's timeout. Two partial mitigations: the installed eval settings
    deny `claude` in the Bash tool (pattern matching, so a tripwire, not a lock). And if `claude --help` at
    `MIN_EVAL_CLI_VERSION` offers a way to read the OAuth token from a file descriptor or a helper instead of the
    environment, the E3b-2 provider uses it and says so in its PR. The README states this limit.
- **E5. Plan check before spending.** The estimate is the sum of each run's case `budget.tokens` (2,000,000 when a case
  has none). A plan above the cap is refused before the confirmation (exit 2, `plan needs about <n> tokens, over the
  5,000,000 cap: narrow it with --case or --reuse`). Before each run starts, if cumulative + that case's budget is
  above the cap, the run is not started and listed as `not run (budget)`. Revision 9 (CISO S3, S5): the estimate is
  summed with saturating addition, so a huge `budget.tokens` makes the plan fail the check instead of wrapping.
  `fogon eval check` refuses a case whose `budget.tokens` is above `EVAL_TOKEN_CAP` or whose `limits.timeout_seconds`
  is above `EVAL_MAX_TIMEOUT_SECONDS` (3,600; a constant, like the cap).
- **E6. Confirmation on a terminal only.** `Spend up to <estimate> tokens (~$<cost> at API prices; cap 5,000,000) on
  <n> runs? [y/N]` is written to and read from `/dev/tty`. Stdin is not a terminal, or `/dev/tty` cannot be opened:
  exit 2 `eval run needs an interactive terminal to confirm spending`, before anything is materialized. No flag
  skips it.
- **E7. The container is the boundary; the login check runs inside it.** The agent (a model with a shell) runs in a
  container that sees only the case's run directory (E12). As a second barrier, the container's entrypoint runs a
  preflight before Claude Code starts: inside the container, `$HOME` and the passwd home of the container user must
  have no `.multica/`, `.config/gh/hosts.yml`, `.git-credentials`, `.ssh/` key, or git `credential.helper`; the
  environment must have no `GH_TOKEN`, `GITHUB_TOKEN`, `GH_ENTERPRISE_TOKEN`, `MULTICA_*`, `SSH_AUTH_SOCK` or
  `DOCKER_HOST`; and `/var/run/docker.sock`, `/run/docker.sock` and any `*.sock` under the run directory must not
  exist. Any finding stops the container with exit code 3 and one line naming the finding (never a value); the turn
  is recorded as `outcome: refused` and nothing else runs. Revision 8 (from the human's check of the E2 image): the
  environment must also have no `ANTHROPIC_API_KEY`, `ANTHROPIC_AUTH_TOKEN`, `ANTHROPIC_BASE_URL`,
  `CLAUDE_CODE_USE_BEDROCK` or `CLAUDE_CODE_USE_VERTEX` (any of them overrides E8's "stored OAuth token only": a key
  bills another account, a base URL sends the token elsewhere); and three confinement facts are checked, because a
  non-root process has `CapEff` 0 even under `--privileged`: the capability bounding set (`CapBnd` of
  `/proc/self/status`) must be 0 (else `--privileged` or `--cap-add`); `/proc/1/comm` must be `docker-init` (else
  `--pid host` or no `--init`); and no `docker0` interface may be visible in `/sys/class/net` (else `--network host`:
  the default bridge network the run uses always has `docker0` in the engine's own namespace and never inside a
  bridged container). These are defense in depth; the host-side argv (E12, AC 60, AC 67) is the primary barrier.
  Revision 9 widens three of them:
  - **Variables (N24).** Any variable whose name starts with `ANTHROPIC_` is a finding (the prefix, not a list), plus
    `CLAUDE_CODE_USE_BEDROCK`, `CLAUDE_CODE_USE_VERTEX` and every other provider switch that the image's Claude Code
    documents. The E3b-1 Developer reads `claude --help` and `--version` in the built image (no tokens), adds any
    other switch to the list and names it in the PR. That version becomes `MIN_EVAL_CLI_VERSION` in E3b-3.
  - **Interfaces (N25).** `docker0` gives no signal on rootless Docker, Podman or a daemon without the default bridge.
    The preflight also refuses when `/sys/class/net` holds anything other than `lo` and exactly one other interface
    (`more network interfaces than a bridged container has`). The README names the engines the check was verified on.
  - **Mounts (R1 of the E2 security review).** The mount allow-list checks the file-system type from `mountinfo`, not
    only the path: `/tmp` must be `tmpfs`; `/proc*` must be `proc`, or `tmpfs` (the engine masks some `/proc`
    paths, such as `/proc/kcore`, with tmpfs or `/dev/null`); `/sys*` must be `sysfs` or `cgroup2`; `/dev*` must be
    `tmpfs`, `devpts`, `mqueue` or `shm`. The Developer checks the table against the `mountinfo` of the built image
    under E12's flags (`FOGON_TEST_DOCKER=1`) and adjusts it only to admit what the engine itself mounts; the PR shows
    that `mountinfo`. Sockets are also looked for under `/dev` and `/tmp`.

  The host-side `HostLogins` check of revision 5 and the
  dedicated eval user are dropped (D55), and with them N10: the container cannot see other users' homes at all.
- **E8. Login is the stored token only.** Inside the container, after the preflight, `claude auth status` must answer
  `loggedIn: true` with `authMethod: "oauth_token"` (the FOGO-57 parser), else exit code 3 as in E7. The token comes
  only from the keychain entry written by `fogon eval setup` (E13); `CLAUDE_CODE_OAUTH_TOKEN` in the caller's
  environment is ignored by `eval run`.
- **E9. Effects are protected from the agent.** Unchanged from revision 5 (`collect` runs on the host, with
  `-c core.hooksPath=/dev/null -c core.fsmonitor=false`, and the tamper snapshot of `origin.git/config`, `hooks/`,
  `info/attributes`, `info/grafts`, `objects/info/alternates`). The residual risk (the agent can rewrite `state.json`,
  which is in the mounted directory) is unchanged; inside the container it can only spoil the eval's own grade.
  Revision 9 (N15): `config/` joins the snapshot. The permissions are installed inside the container (E16), so the
  host cannot hash them before the turn. Instead, the host renders the expected install for the side's role from the
  same permissions source and installer (into a scratch directory, before `docker run`). At collect, every file under
  `config/roles/<role>/claude/` that the installer writes (`settings.json` and the guard policy) must equal the
  rendered one. A difference, or a missing file, marks the record `tampered`. Other files Claude Code writes there
  (session state, caches) are not compared. The read-only second bind mount was considered and rejected: it would
  move the install to the host, where the guard binary is not root-owned, and it would amend AC 60.
- **E10. No agent can start a real run (ADR 0011).** Three barriers: (1) `fogon eval run`, `fogon eval setup` and
  `fogon eval grade --judge` exit 2 before anything else when an agent marker is set: `CLAUDECODE`,
  `CLAUDE_CODE_ENTRYPOINT`, `MULTICA_CLI_PATH`, any `MULTICA_*`, `FOGON_AGENT_CLI_STATE`; (2) the `/dev/tty`
  confirmation (E6), and the hidden prompt of `eval setup` also reads `/dev/tty`; (3) the token exists only in the
  keychain of the account that ran `fogon eval setup` and only that entry is used (E8): the brigade's agents run as
  `fogon` (D32), whose keychain has no eval entry. Andrew's assistant runs inside Claude Code, so it can prepare and
  explain, run `fogon doctor`, `fogon eval check|grade|compare|replay`, but `fogon eval setup` and `fogon eval run`
  are typed by the human in a plain terminal (ADR 0011 decision 1: no agent can start a real run).
- **E11. One image, versioned in the repo, built locally (ADR 0014 decision 1).** `evals/harness/Dockerfile` (with
  `evals/harness/.dockerignore`) builds the image `fogon-eval:<tag>` in two stages: a builder stage that compiles
  `fogon` and `fogon-agent-cli-emulator` from the repository (`cargo build --release --locked`) and a runtime stage
  with the base image, `git`, Claude Code at a pinned version, the two binaries in `/opt/fogon/bin` (owned by root,
  mode 755), and `multica` and `gh` as symlinks to the stand-in in `/opt/fogon/stand-ins` (first on `PATH`). Every
  `FROM` is pinned by digest; Claude Code by version and SHA-256. `<tag>` is the first 12 hex digits of a hash of the
  Dockerfile, `Cargo.lock` and the git tree id of `crates/` (computed with `git`), so a stale image is detected. The
  image is built only on the user's machine and never pushed to a registry (Claude Code's license does not allow
  redistributing it). Base and Claude Code distribution: ADR 0014 decision 1, option A (accepted): the official Rust
  toolchain image of `rust-toolchain.toml`'s version, slim variant, because the developer and DevOps cases run `cargo
  test` on the fixture; plus the official native Claude Code build.
- **E12. What the container sees and may do.** `docker run --rm --init --name fogon-eval-<run id>` with:
  `--user <host uid>:<host gid>` (refused when the host uid is 0); `--read-only`; `--tmpfs /tmp:rw,nosuid,nodev,size=512m`;
  `--cap-drop ALL`; `--security-opt no-new-privileges`; `--pids-limit 512`; `--memory 4g`; `--cpus 2`; one bind
  mount, the case's run root at `/eval` (read-write: `run/`, `origin.git`, `state.json`, `config/`, `home/`), and no
  other mount or volume; no `--privileged`, no `--network host`, no device, no published port; `--workdir
  /eval/run`; environment set explicitly with `-e NAME=value` for non-secret values (Part D's allowlist mapped to
  `/eval` paths, `HOME=/eval/home`, `CARGO_NET_OFFLINE=true`, `CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC=1`,
  `DISABLE_TELEMETRY=1`, `DISABLE_ERROR_REPORTING=1`) and `-e CLAUDE_CODE_OAUTH_TOKEN` (name only: the value is taken
  from the `docker` client's own environment, so it is never on a command line). The `docker` client process gets the
  token in its environment and nothing else secret. Revision 9 (R2 of the E2 security review): `ContainerSpec::new`
  refuses a run root that contains `,`, `"`, `=` or a control character, because `--mount` is a CSV field and such a
  path could add mount options (`--out` is user input). Revision 9 (N24): the `docker` client's environment is built
  from an empty environment plus the variables it needs to find the engine (`PATH`, `HOME`, `DOCKER_HOST`,
  `DOCKER_CONTEXT`, `DOCKER_CONFIG`) and the token, so nothing else the caller has set (`ANTHROPIC_API_KEY`,
  `HTTPS_PROXY`) reaches it.
- **E13. The token: set once, passed per run.** `fogon eval setup` asks for the Claude Code token with a hidden prompt
  on `/dev/tty` (the existing `rpassword` path of `fogon login`), checks it looks like a token (prefix `sk-ant-oat`,
  no whitespace; the value is never echoed), and stores it with the FOGO-47 `CredentialStore` under a new key
  (`CredentialKey::eval_provider()`: service `dev.fogon.eval`, account `claude-code`, label `Fogón: eval Claude Code
  token`). `fogon eval run` reads it, puts it only in the environment of the `docker` client it spawns, and drops it
  when the run ends. It is never written to a file, the image, a build argument, a label or a log; records and output
  go through Part D's redaction with it as the secret. `fogon eval setup --forget` deletes the entry. Residual risk,
  stated: while a run's container exists, anyone who can talk to that Docker engine (the same user, or root on the
  Colima VM) can read its environment with `docker inspect`; `--rm` removes it at the end.
- **E14. Engine: any Docker-compatible engine, Colima on macOS.** Fogón talks to the engine only through the `docker`
  CLI (current context, or `DOCKER_HOST` as the user set it): `docker version`, `docker image inspect`, `docker build`,
  `docker run`, `docker kill`. Tested with Colima on macOS (the agents' machine already uses it, D37) and Docker Engine
  on Linux. `fogon doctor` adds three lines, warnings only (evals are optional, so they never fail doctor):
  `eval engine: Docker <server version> (context <name>)`, or `eval engine: not found (install Docker; on macOS: brew
  install colima docker && colima start)`, or `eval engine: not running (start it: colima start, or Docker Desktop)`;
  `eval image: fogon-eval:<tag> present` or `missing or out of date (run: fogon eval setup)`; `eval token: stored in
  <keychain name>` or `not set (run: fogon eval setup)`. Each probe has a 10-second timeout; output from the engine is
  printed through the existing sanitizer.
- **E15. Network egress (ADR 0014 decision 2).** Needed: HTTPS to the Anthropic API (`api.anthropic.com:443`), which
  is all Claude Code needs with non-essential traffic disabled (E12). Not needed: everything else (the fixture has no
  dependencies and cargo runs offline; git remotes are local; the stand-ins make no network call). Decided in ADR
  0014 (option A): the default bridge network with non-essential traffic disabled; the allow-list proxy waits until
  community brigades are evaluated (D52). The image build (`fogon eval setup`) needs the network to fetch the base images,
  crates and Claude Code; the run does not.
- **E16. Process layout.** The image's entrypoint is `/opt/fogon/bin/fogon eval container-turn`, a hidden subcommand
  that only runs where `/.dockerenv` exists: it runs the preflight (E7), installs the role's permissions into
  `/eval/config` with the existing installer (the guard `/opt/fogon/bin/fogon` is owned by root, so the installer's
  rule against a guard owned by the installing user holds), probes the login (E8), then `exec`s Claude Code with the
  arguments the host passed. The host side (`fogon eval run`) does everything else: selection, plan, confirmation,
  materialize, `docker run`, the live count, kill, collect, redact, record.

### Behavior

`fogon eval setup [--forget] [--rebuild]` (E2)

1. Agent markers (E10) → exit 2. No engine or not running → exit 2 with E14's hint. Revision 9 (R3 of the E2
   security review): when the OS user cannot be determined (`id -un` fails or cannot run), the agents'-account check
   refuses (`cannot tell the OS user`) instead of passing.
2. Token: when the keychain has no eval entry (or with `--rebuild` and the user asks to replace it), the hidden prompt
   on `/dev/tty`, then store (E13). No `/dev/tty` → exit 2.
3. Image: when `fogon-eval:<tag>` is missing (or `--rebuild`), `docker build -f evals/harness/Dockerfile -t
   fogon-eval:<tag> .` from the repository root, streaming the build output through the sanitizer. Old
   `fogon-eval:*` images are listed with the command to remove them (never removed automatically).
4. A smoke check: `docker run` of the image with `fogon eval container-turn --preflight-only` under E12's flags,
   without a token; it must print `preflight: ok`.
5. Prints `eval setup: ok (image fogon-eval:<tag>, token in <keychain>)`. Exit 0; 2 on any failure.

`fogon eval run --baseline <roles-dir> --candidate <roles-dir> [--baseline-workflow <file>] [--candidate-workflow
<file>] [--case <id>]... [--repeat <k>] [--reuse <dir>] [--evals <dir>] [--factory <file>] [--out <dir>] [--keep]` (E3)

1. In this order, each refusal exiting 2: agent markers (E10); engine running and `fogon-eval:<tag>` present for the
   current tree (else `run: fogon eval setup`); eval token in the keychain (else `run: fogon eval setup`); the image's
   Claude Code version at least `MIN_EVAL_CLI_VERSION`; selection (E2) and reuse (E3); the plan check (E5); the
   terminal (E6). All before the first materialize. Revision 9 (N22): after the image check, any running
   `fogon-eval-*` container left by an earlier invocation is listed with the command to stop it (`docker kill
   <name>`); the run is not refused for it, and Fogón never stops it on its own.
1b. Revision 9: the run id is generated: the last 16 hex digits (the random part) of a UUID v7 from the workspace's
   `uuid` dependency, used as `fogon-cli`'s own dependency with no new feature. It is never derived from a case id, a path or other user
   input. While runs are under way, SIGINT and SIGTERM make the CLI stop the current container through the same kill
   escalation as the cap (E4), record the turn as `outcome: crashed` with `interrupted`, and exit 2 without starting
   another run. The handler uses tokio's `signal` feature (tokio is already a dependency of `fogon-cli`, ADR 0002;
   `unsafe_code` is forbidden, so no raw `sigaction`). Resolved in a scratch worktree: `fogon-cli`'s tokio gains
   `signal`. In `Cargo.lock`, that adds one edge from tokio to `signal-hook-registry` 1.4.9, which is already locked
   (it comes through the Linux keychain path, `zbus`). No new package, and `cargo deny check licenses` passes. This
   is a feature of an approved dependency, not a new one, so there is no ADR. The CISO may ask for one.
2. Print the plan (cases, sides, repeats, reused records, estimate, image tag) and ask for confirmation (E6).
3. Run one at a time, baseline then candidate per case: materialize (Part D) with the role's permissions source in
   `config/`; `docker run` (E12) with the turn's arguments; read the stream (E4); on container exit code 3 record
   `outcome: refused` with the preflight's line and stop the invocation (the environment is wrong, not the case);
   collect and tamper-check on the host (E9); redact (E13); write `<out>/<case>.<side>.<n>.json`; grade; print one
   line with cumulative tokens.
4. Stop on the cap (E4) or the timeout (`docker kill`, `outcome: timeout`). Print the summary as `compare` does, then
   `not run (budget)` lines. Exit 0 when every pair has no regression, 1 when any regresses or a run failed, 2 refused.

The Claude Code arguments are those of revision 5 (`-p <per-turn message> --output-format stream-json --verbose
--model <model> --max-turns <n> --permission-mode bypassPermissions`), with `CLAUDE_CONFIG_DIR=/eval/config/roles/<role>/claude`.
The Developer reads flags and version with `docker run ... claude --help` / `--version` inside the built image (no
tokens), records the version in the PR as `MIN_EVAL_CLI_VERSION`, and encodes the stream's event shapes in a provider
emulator example script. **No agent performs a real run (E10).** The first real run is the human's confirmation run,
typed in a plain terminal, on one case, under the cap; the Chief of Staff asks for it at `ready_for_human` of E3b-3 and
its output is pasted into the PR. If the real events differ from the emulator script, the PR goes back to `in_dev`.

### Where the code goes (D42)

- `fogon-core::evals`: the cap counter and stream accounting (E4), plan and selection (E2, E3, E5), the
  `ContainerSpec` value (image, mounts, env names and values, limits; E12), the preflight rules over a fake filesystem
  view (E7), the use cases `eval_setup` and `run_real`. Ports: `ContainerEngine` (status, image present, build, run
  with a line callback, kill), `AgentProvider` (the turn's argv, the login probe's argv, parsing one stream line into
  a core `StreamEvent`), `CredentialStore` (existing), `Terminal` (confirm, hidden prompt).
- New adapter crate `fogon-docker`: `ContainerEngine` over the `docker` CLI with `std::process` (no new dependency).
  It is also the seed of the Phase 4 Docker runtime (D29).
- `fogon-claude-code`: `AgentProvider` for Claude Code.
- `fogon-cli`: `fogon eval setup`, `fogon eval run`, `fogon eval container-turn` (hidden), doctor's eval lines.
- `evals/harness/Dockerfile`, `.dockerignore`.

### Acceptance criteria (Part E)

E1 (FOGO-64):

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

E2 (the eval container):

57. The Dockerfile pins every `FROM` by digest and Claude Code by version and SHA-256 (a test reads the Dockerfile and
    fails on an unpinned `FROM` or a missing checksum); it has no `ARG` or `ENV` carrying a secret and no `COPY` of
    anything outside the repository context; `.dockerignore` excludes `target/`, `.git/`, `.env*`, `.fogon/tmp/` and
    `evals/runs/`.
58. The image tag changes when the Dockerfile, `Cargo.lock` or `crates/` change, and not otherwise (unit test of the
    tag function with a fake tree id).
59. `fogon eval setup` with a fake engine and a fake keychain: stores the token read from the terminal under
    `dev.fogon.eval`/`claude-code`; never prints it; refuses without `/dev/tty`; refuses with each agent marker; skips
    the prompt when an entry exists; `--forget` deletes the entry; a build failure exits 2 with the engine's output
    sanitized.
60. `ContainerSpec` for a run has exactly the flags of E12 (unit test on the argv the `fogon-docker` adapter builds):
    one bind mount to `/eval`, `--read-only`, `--cap-drop ALL`, `no-new-privileges`, limits, no `--privileged`, no
    host network, no other `-v`/`--mount`, and `-e CLAUDE_CODE_OAUTH_TOKEN` without a value; the token value is in
    the child's environment only. A host uid of 0 is refused.
61. Preflight (E7), unit tests over a fake filesystem view: each credential file, each variable and each socket path
    is a finding; a clean view passes. With Docker available (`FOGON_TEST_DOCKER=1`, run by the Developer on Colima
    and on Linux, output in the PR): the built image's `--preflight-only` prints `preflight: ok`; the same with
    `-v ~/.ssh:/eval/home/.ssh:ro` or `-v /var/run/docker.sock:/var/run/docker.sock` exits 3 naming the finding.
62. `container-turn` refuses (exit 2) to run where `/.dockerenv` does not exist.
63. `fogon doctor` prints the three eval lines for: no `docker` CLI, engine not running, running with image missing,
    image present, token stored, token missing (fake engine and keychain); they never change doctor's exit status.
64. `evals/README.md` explains setup on macOS (Colima) and Linux in a few commands, what the container can and cannot
    see, the network egress (E15), and that `fogon eval setup` and `fogon eval run` are typed by the human in a plain
    terminal.

E3 (`fogon eval run`), split in revision 8: **E3a (FOGO-73)** owns AC 29–33, 36, the fake-engine part of 37 (the
value the fake engine receives and the redaction of a planted echo in the scripted stream), 41 and 66, all through
`run_real` with a fake engine, a fake provider and a fake workspace. E3b was split in three in revision 9:

- **E3b-1 (FOGO-82)** owns 41, 68, 69 and 70–75 (hardening; no entry point).
- **E3b-2 (FOGO-83)** owns 38, 39, 41, 76 and 77 (provider and container workspace; no entry point).
- **E3b-3 (FOGO-84)** owns 34, the CLI part of 37 (caller's `CLAUDE_CODE_OAUTH_TOKEN` ignored, nothing under the run root
  or in terminal output), 40 (for `eval run` and `eval setup`; `grade --judge` is tested by F, AC 52), 41, 55, 65, 67, 78 and
  79.

29. Case selection: with a candidate that changes only the CISO's `ROLE.md`, only CISO cases are planned; a change to
    the workflow preamble plans every case; identical packs exit 0 with `nothing to evaluate`. `--case` cannot add an
    unchanged case.
30. `--reuse`: a baseline record with equal inputs (including the image id) is reused; one differing in any input
    field is not.
31. A plan over the cap is refused before the confirmation and before anything is materialized (exit 2, E5).
32. The live cap, with a fake engine replaying a scripted stream: crossing 5,000,000 mid-turn kills the container
    (the fake records `kill <name>`), the record has `outcome: budget` and the usage counted up to the kill, no
    further case runs, the rest are `not run (budget)`. `EVAL_TOKEN_CAP` is a constant. The stream repeats one
    message's usage (counted once), has a subagent message (counted), and ends with a `result` total higher than the
    live sum (the higher one is kept).
33. Partial usage is recorded and counted toward the cap on `timeout`, `crashed`, `refused` and `budget` outcomes.
34. Without a terminal on stdin, or without an openable `/dev/tty`: exit 2 before materializing; under a
    pseudo-terminal, any answer but `y`/`yes` exits 2 with nothing run.
36. A container exiting 3 (preflight or login probe) records `outcome: refused` with the finding and stops the
    invocation.
37. The token's value never appears in a record, the terminal output or any file under the run root (test plants an
    echo of it in the scripted stream and in a comment: `[redacted]`); `CLAUDE_CODE_OAUTH_TOKEN` in the caller's
    environment is ignored (the fake engine receives the keychain value).
38. The Claude Code arguments and `CLAUDE_CONFIG_DIR` are as in "Behavior" (unit test on the argv), and the installed
    `settings.json` in `config/` carries the candidate role's guard policy.
39. Tampering: unchanged from revision 5 (one test each for `config`, a hook, `info/attributes`, `info/grafts`,
    `objects/info/alternates`).
40. Agent markers (E10), binary tests under a pseudo-terminal: with each marker set, `fogon eval run`, `fogon eval
    setup` and `fogon eval grade --judge` exit 2 with `real runs cannot start inside an agent session` before any
    other check and with no engine call.
41. No test in `make check` spends tokens or needs Docker: they use the fake engine and the provider emulator. Tests
    with a real engine are opt-in (`FOGON_TEST_DOCKER=1`) and never call the Anthropic API.
55. `MIN_EVAL_CLI_VERSION`: an image whose Claude Code is older is refused before any run (exit 2).
65. Missing image for the current tree, or missing token: exit 2 with `run: fogon eval setup`, before the plan.
66. A run killed on timeout removes its container (`docker kill`, `--rm`), and the invocation ends with no
    `fogon-eval-*` container left running (fake engine records the calls).
67. (E3b-3; revision 8, made an allow-list in revision 9 per N24) A unit test goes through the CLI's wiring, not only
    `ContainerSpec`. The full `docker run` argv that `fogon eval run` builds for a turn equals, element by element, an
    expected argv written out in the test:
    - E12's flags in `run_args`' order: `--rm --init --name fogon-eval-<run id>-<n> --user <uid>:<gid> --read-only
      --tmpfs ... --cap-drop ALL --security-opt no-new-privileges --pids-limit 512 --memory 4g --cpus 2`;
    - exactly one `--mount` to `/eval`, then `--workdir /eval/run`;
    - the `-e` names exactly E12's list (Part D's allowlist mapped to `/eval`, `HOME`, `CARGO_NET_OFFLINE`,
      `CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC`, `DISABLE_TELEMETRY`, `DISABLE_ERROR_REPORTING`,
      `CLAUDE_CODE_OAUTH_TOKEN` without a value);
    - then the image and the turn's arguments.

    Any extra element fails the test. That includes `--privileged`, `--cap-add`, `--network`/`--net` in any form,
    `--pid`, `--ipc`, `--userns`, `--device`, `-p`/`--publish`, a second `-v`/`--mount`, and an `-e` named
    `ANTHROPIC_*`, `HTTPS_PROXY` or `NODE_EXTRA_CA_CERTS`. The `docker` client's environment is exactly E12's
    revision 9 list plus the token. With `ANTHROPIC_API_KEY`, `ANTHROPIC_BASE_URL`, `HTTPS_PROXY` and
    `NODE_EXTRA_CA_CERTS` set in the caller's environment, none of them reaches it (the fake engine records the
    environment it was given).
68. (E3b-1, revision 8; N25 added in revision 9) Preflight confinement facts (E7), unit tests over a fake view. Each
    of these is a finding:
    - a non-zero `CapBnd` (`capability bounding set not empty`);
    - a `/proc/1/comm` other than `docker-init` (`not under docker-init (pid namespace shared?)`);
    - a visible `docker0` interface (`host network visible`);
    - a `/sys/class/net` holding anything other than `lo` and exactly one other interface (`more network interfaces
      than a bridged container has`).

    A clean view passes. With `FOGON_TEST_DOCKER=1`, on Colima, with the output in the PR: `--preflight-only` exits 3
    naming the finding under each of `--privileged`, `--cap-add SYS_ADMIN`, `--pid host` and `--network host`, and
    still prints `preflight: ok` under E12's flags. These runs are the Developer's, or the human's at
    `ready_for_human` when the agent guard blocks those command lines, as it did for AC 61.
69. (E3b-1, revision 8; prefix in revision 9 per N24) Unit test: any variable named `ANTHROPIC_*` in the container's
    environment is a preflight finding. The test covers at least `ANTHROPIC_API_KEY`, `ANTHROPIC_AUTH_TOKEN`,
    `ANTHROPIC_BASE_URL` and an invented `ANTHROPIC_FOO`. So is each of `CLAUDE_CODE_USE_BEDROCK`,
    `CLAUDE_CODE_USE_VERTEX` and any other provider switch the E3b-1 PR names from `claude --help`. With
    `FOGON_TEST_DOCKER=1`, `-e ANTHROPIC_API_KEY=x` exits 3 naming the variable, never its value.

Revision 9, carried from the security reviews of E2 (R1–R3) and E3a (S1–S5), and the E3 design review (N12, N15,
N22, N25):

70. (E3b-1, S1) Kill escalation with a fake engine and a fake client child. The engine ignores the first `kill`; the
    runner retries until `run` returns; the fake records at least two `kill <name>` calls. When every `kill` is ignored,
    the client child gets SIGTERM after the grace, then SIGKILL, and `run` returns. The grace and retry intervals are
    injectable, so the test takes no real seconds.
71. (E3b-1, S2) A usage line whose message id is over 128 bytes counts as unparsed and adds no usage. A stream with
    100,001 distinct ids kills the container with `outcome: crashed`. Both use the fake engine.
72. (E3b-1, S3, S5) A case with `budget.tokens` near `u64::MAX`, planned with others, makes the plan check refuse
    instead of wrapping (core test). `fogon eval check` refuses `budget.tokens` above `EVAL_TOKEN_CAP` and
    `limits.timeout_seconds` above `EVAL_MAX_TIMEOUT_SECONDS`, naming the case and the field. The six suite cases
    still pass `check`.
73. (E3b-1, S4) `Inputs` has an `image` field. A baseline record equal in every input except `image` is not reused,
    and a record without `image` is not reused (core test over a fake workspace).
74. (E3b-1, S5) A fake container that prints nothing while the fake run-root size grows past 2 GiB is killed with
    `outcome: crashed` (disk) before its timeout. The poll interval is injectable.
75. (E3b-1, R1–R3) Unit tests:
    - (R1) Over a fake `mountinfo`, each of these is a finding: a bind mount at `/tmp` (not `tmpfs`); a non-`proc`,
      non-`tmpfs` mount under `/proc`; a mount under `/dev` that is not `tmpfs`, `devpts`, `mqueue` or `shm`; and a
      socket under `/dev` or `/tmp`.
    - (R2) `ContainerSpec::new` refuses a run root containing `,`, `"`, `=` or a control character.
    - (R3) With an `id` that fails, `fogon eval setup` refuses with `cannot tell the OS user`.
76. (E3b-2, N15) With a real workspace on a temporary directory, collect compares `config/roles/<role>/claude/`
    against the host's rendered install. Changing `settings.json` or the guard policy after the install, or deleting
    either, marks the record `tampered`. A new session file in that directory does not.
77. (E3b-2, N12) The installed eval settings deny `claude` in the Bash tool: a unit test runs the guard's matcher
    over the installed policy and checks that `claude -p x` and `/usr/local/bin/claude -p x` are denied. The README
    states that the cap bounds only the agent's own session, and that the timeout bounds what the agent starts.
78. (E3b-3, N22) Fake engine:
    - At start, a running `fogon-eval-*` container is printed with `docker kill <name>`, and nothing is killed.
    - Under a pseudo-terminal, SIGINT and SIGTERM during a run make the fake record `kill <name>` and end the invocation
      with exit 2. No further run starts, and the turn's record has `outcome: crashed` with `interrupted`.
79. (E3b-3) The run id is 16 lowercase hex digits (1b). Two invocations get different ids, and no id contains
    a case id or a path component.

## Part F — model-graded prose (`fogon eval grade --judge`), per ADR 0011 decision 2 (accepted: option B)

Approved in revision 5; revision 6 only moves the grader into the eval container (F3, F4, AC 46, 52). Depends on
Part E3: it judges only real-run records, and it reuses E's container, provider invocation, login probe,
confirmation and token cap. It also needs AC 43 (the predicate that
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
  invocation, the same token (keychain entry of `fogon eval setup` only), and the same preconditions: no agent
  markers (E10), `/dev/tty` (E6). The grader runs in the eval container (E11–E16) like an agent turn, with an empty
  work directory as its only mount content: no case files, no `state.json`, no `origin.git`.
- **F4. A grader that can only answer.** One provider call per message (all of its applicable `judge` criteria at
  once), in the eval container with a fresh empty mounted directory, with a fresh `CLAUDE_CONFIG_DIR` whose `settings.json` denies every
  tool and has no hooks, MCP servers or memory files, `--max-turns 1`, the model from F1, and every tool disabled on
  the command line (the flag for an empty tool set in the installed Claude Code, read from `claude --help` and recorded
  in the PR). Three barriers, because the flag's name has changed across Claude Code versions: the deny-all
  `settings.json`, the CLI version check (`MIN_EVAL_CLI_VERSION`, AC 55, also applied to the grader), and the
  container, which holds nothing but an empty directory. The human's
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
46. The grader is invoked in the eval container (E12's flags, AC 60) with `--max-turns 1`, the pinned model, the empty
    tool set, an empty mounted directory, and a fresh config dir whose `settings.json` denies every tool and has no
    hooks. A provider emulator reporting a version below `MIN_EVAL_CLI_VERSION` is refused (exit 2)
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
    like an agent (same tests as AC 31–34, through the grader path); agent markers refuse it (AC 40, through `grade
    --judge`); the token comes only from the keychain (AC 37).
53. No test spends tokens: every Part F test uses the fake engine and the provider emulator.

## Requests to the Chief of Staff

- ADR 0014 is accepted (1 = A, 2 = A). Next: the CISO's design review of revisions 6–7 (E2, E3, and the container
  changes to F), on FOGO-72.
- The human's part (confirmed: a person only): run `fogon eval setup` once (it asks for the token) and type the one
  confirmation run at `ready_for_human` of E3b-3 (FOGO-84), both in a plain terminal. The assistant prepares and verifies
  everything else. The dedicated eval user of revision 5 is no longer needed (D55).
- Non-blocking, optional: a DevOps job that builds the eval image weekly (no tokens, no secret) so a broken digest or
  Claude Code checksum is caught before someone needs a real run. A gate/CI change, so it is DevOps's call.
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

## Revision 6 (2026-12-06): real runs in a container (D55)

- Andrew decided D55: real runs (Part E) run in a Docker container with an image versioned in the repo, instead of a
  dedicated OS user. The eval user, the host-side `HostLogins` check and N10 are dropped; the login check moves inside
  the container as a second barrier (E7).
- Part E is split for size: **E1** (FOGO-64: AC 42–43, unchanged), **E2** (the eval container: Dockerfile, `fogon eval
  setup` with the token in the FOGO-47 keychain, `fogon-docker` adapter, `container-turn` preflight, doctor lines; AC
  57–64), **E3** (`fogon eval run` in the container; AC 29–34, 36–41, 55, 65–66). AC 35, 54 and 56 are removed.
- New decisions E11–E16: image and tag, container flags and mounts, token handling, engine and doctor, egress,
  process layout. E4, E7, E8, E10 rewritten for the container; E9 unchanged.
- **ADR 0012 (`proposed`, renumbered 0014 in revision 7)**: the image's base and Claude Code distribution (decision 1)
  and network egress (decision 2). E2 and E3 wait for it.
- Part F: the grader runs in the eval container with an empty mounted directory (F3, F4, AC 46, 52, 53).
- Interpretation flagged to the Chief of Staff: D55's goal says "anyone, Andrew or his assistant, runs `fogon eval
  setup` once and then `fogon eval run`", while ADR 0011 decision 1 and E10 (kept, as asked) say no agent can start a
  real run. The spec keeps E10: the assistant can prepare and check everything, but `setup` (hidden token prompt) and
  `run` (spending confirmation) are typed by the human in a plain terminal.

## Revision 7 (2026-12-06): ADR 0014 accepted

- The container ADR is renumbered from 0012 to **0014**: 0012 is the shared Rust compilation cache ADR (FOGO-71,
  PR #42, opened first) and 0013 the QA ADR (FOGO-74). Every reference is updated.
- ADR 0014 is accepted (Andrew): decision 1 = A (official Rust slim image plus Claude Code's native build), decision
  2 = A (default network, non-essential traffic off; the allow-list proxy waits for D52). E11 and E15 now state the
  decision instead of the recommendation. No other design change.
- Confirmed by the human: a person only. `fogon eval setup` and `fogon eval run` are typed by a person in a terminal;
  the assistant prepares and verifies everything else. E10 and ADR 0011 decision 1 are unchanged.
- Next: the CISO's design review of revisions 6–7 on FOGO-72 (E2), covering E3 (FOGO-73) and F's container changes.

## Revision 8 (2026-12-06): E3 split for size, findings of the E2 image check

- The Developer measured E3 at about 1,180 lines after reading E2's merged code: the estimate of 650 missed the
  container workspace (the `/eval` layout, permissions in `config/`, the tamper check on the container's run root),
  which does not exist because `replay` is host-path based. E3 is split by behavior, following the Developer's cut:
  **E3a (FOGO-73, stage 6, about 530 lines)** is the `run_real` core that decides what runs and stops spending
  (selection, reuse, plan, live cap, kill, outcomes; fake engine and provider), plus `fogon-docker` run with a line
  callback and `kill`; **E3b (FOGO-82, stage 7, about 720 lines)** is the command a person types (Claude Code
  provider, container workspace, tamper check, `/dev/tty` confirmation, agent markers, version check) and the
  additions below. F (FOGO-65) moves to stage 8. The AC are assigned in "Acceptance criteria (Part E)".
- From the human's check of the E2 image (Claude Code 2.1.332): `--privileged`, `--cap-add SYS_ADMIN`, `--network
  host`, `--pid host` and `ANTHROPIC_API_KEY` passed the preflight. Decisions: (1) AC 67 pins the full argv of `fogon
  eval run` against all of them (the primary barrier, E12); (2) the cheap in-container checks are adopted as defense
  in depth (E7, AC 68): `CapBnd` instead of `CapEff`, because a non-root process has `CapEff` 0 even when privileged;
  PID 1 must be `docker-init`; no `docker0` interface; (3) `ANTHROPIC_API_KEY` in the container **is** a finding,
  with `ANTHROPIC_AUTH_TOKEN`, `ANTHROPIC_BASE_URL`, `CLAUDE_CODE_USE_BEDROCK` and `CLAUDE_CODE_USE_VERTEX` (E7, E8,
  AC 69): each overrides "the stored OAuth token only". All three land in E3b.
- No new dependency, framework or service. No ADR. The CISO reviews the split and the three additions.

## Revision 9 (2026-12-06): E3b split in three, carried security findings placed

- **Why.** The E3b Developer measured about 1,260 production lines after reading E3a's merged code. The 720 estimate
  left out the findings carried from the E2 and E3a security reviews and the E3 design review (about 290 lines). The
  human asked that these findings land before the first real run.
- **The split.** E3b is split by behavior, in a chain where only the last part adds an entry point:
  - **E3b-1** (FOGO-82, stage 7, about 420 lines) hardens what is already merged;
  - **E3b-2** (FOGO-83, stage 8, about 500 lines) adds the Claude Code provider and the container workspace with its
    tamper check;
  - **E3b-3** (FOGO-84, stage 9, about 420 lines) adds the `fogon eval run` command.

  The Developer proposed two parts: the hardening, then a part of about 840 lines. That second part is over the
  guideline of about 800, and a provider and workspace that tests can verify without a CLI are a behavior of their
  own, so it is split again. F (FOGO-65) moves to stage 10.
- **Findings placed** (CISO suggestions followed, except where stated):
  - S1 kill escalation: E4, AC 70.
  - S2 bounded id set: E4, AC 71.
  - S3 saturating plan: E5, AC 72.
  - S4 `Inputs.image`: E3, AC 73.
  - S5 disk poll and `check` limits (`EVAL_MAX_TIMEOUT_SECONDS` = 3,600): E4, E5, AC 72 and 74.
  - R1 mount types: E7, AC 75.
  - R2 run-root characters: E12, AC 75.
  - R3 OS user: `eval setup` step 1, AC 75.
  - N12 stated, with `claude` denied in Bash: E4, AC 77.
  - N15 `config/` tamper check: E9, AC 76. This compares against a host-rendered install. The read-only second mount
    is rejected (reason in E9).
  - N22 signals and leftover containers: `eval run` steps 1 and 1b, AC 78.
  - N24: AC 67 becomes an exact allow-list, and the `docker` client's environment is built from empty (E12). AC 69
    covers the `ANTHROPIC_` prefix.
  - N25 interface count: E7, AC 68.
  - Run id generated: step 1b, AC 79.
- **Dependency note.** SIGINT/SIGTERM handling needs tokio's `signal` feature in `fogon-cli`. This was resolved in a
  scratch worktree: one lockfile edge to `signal-hook-registry` 1.4.9, already locked, and the licenses pass. It is
  a feature of a dependency approved in ADR 0002, not a new package, so there is no ADR. It is flagged for the CISO.
- No new framework, service or package. No ADR.
