# Brigade evals

A brigade eval measures a role's turn by its **effects**, not by what the agent says: the final status, the
comments (with their headers), metadata, files on branches, pull requests, created issues and refused calls.
The design is `.fogon/specs/FOGO-59.md` (D48).

## What runs where

| Tier | What it checks | Tokens | Command |
| --- | --- | --- | --- |
| T0 static | cases, fixtures, rubric and records are valid and coherent | none | `fogon eval check` |
| T1 grader goldens | the grader gives the expected grade on committed records | none | `fogon eval grade` |
| T2 scripted replay | the whole harness end to end with scripted agents (no model) | none | `fogon eval replay` |

`fogon eval compare <baseline-dir> <candidate-dir>` compares two directories of records (no tokens): it refuses
sides that differ in a suite input (case, fixture, brief, rubric version, runner, provider, image), lists the
brigade inputs under test (`ROLE.md` and workflow blobs), and prints, per case, `pass k/n -> k'/n'`, the median
tokens, cost and time with the percent change, and the rubric criteria that failed; then the aggregate statistics
below. Exit 1 only when the aggregate pass rate is `worse`.

### The model of a role

Each side runs the role under test on the model of its own `ROLE.md` (`defaults.model`, an alias such as `opus` or
`sonnet`, or a model id): `fogon eval run` passes it as `--model` to Claude Code, and the run record keeps it in
`inputs.model`. A `ROLE.md` without `defaults.model` passes no flag, so the provider's default applies. The model is
therefore a brigade input under test, not a suite input: a model experiment is a candidate pack whose `ROLE.md`
differs from the baseline's only in `defaults.model` (for example the CISO on `sonnet`). The role's blob changes, so
its cases run again on that side and `compare` lists `roles/<role>` under test. The model of a case file's own
`model:` is used only when the role has none. The brigade install carries the same `defaults.model` to the Multica
agent (`model` on create, and on update when it differs); a role without one never changes the model of its agent.

### Reading a comparison

A few runs per case cannot tell a change from noise, so `compare` (and the summary at the end of `eval run`, which
uses the same code) never calls a single case a regression. It reports:

- **Pass rate per side**: all compared runs pooled, with a 95% Wilson score interval,
  `pass rate: baseline 49/54 = 90.7% [80.1%, 96.0%] -> candidate 51/54 = 94.4% [84.9%, 98.1%]`.
- **Paired difference** (candidate minus baseline pass rate): a two-level bootstrap. Each of 10,000 resamples picks
  the cases with replacement, then, for each picked case, resamples its runs with replacement, independently per side;
  the statistic is the mean over the picked cases of (candidate pass fraction minus baseline pass fraction). Resampling
  runs matters: it accounts for the noise within a case, which a bootstrap over cases alone ignores (with 3 runs per
  case that gives intervals that are too narrow). The interval is the 2.5th to 97.5th percentile. The generator is
  splitmix64 with a fixed seed (`0x464f474f4e5f4556`), so the same records always print the same numbers. The verdict
  is `better` when the interval is entirely above 0, `worse` when entirely below, else `tie (within noise)`.
  `regressions: 1` means `worse` (and exit code 1); `improvements: 1` means `better`; both are otherwise 0.
- **Tokens, cost and time**: the median over all runs of each side, and the same two-level bootstrap of the relative
  change of that pooled median (the runs of the resampled cases are pooled and the medians taken again). Verdict
  `lower`, `higher` or `tie (within noise)` by the same rule. A metric a side did not record is not shown.
- **Too few samples**: any verdict other than a tie needs at least 2 cases and at least 2 runs per side in every
  compared case. Otherwise the pass-rate difference and every metric print `tie (too few samples: <n> cases, <m> runs
  per side)` (`m` is the fewest runs on one side of any case), no interval, and `regressions` and `improvements` stay
  0. So one case, or one record per side, never fails a comparison.
- **Per case**: `pass k/n -> k'/n'` is labeled `(within noise)` unless a two-sided Fisher exact test on the 2x2 table
  (passes and fails per side) gives p < 0.05, then `(significant, p=...)`. With 3 runs per side the smallest possible
  p-value is 0.1, so a case is never significant at that size, by design: it takes about 8 runs per side to see a
  drop from all passes to two in ten. Cases whose candidate passed fewer runs are listed under `cases with fewer
  passes (within noise unless marked)`, with their p-value; they never change the exit code.

- **How the agent worked**: a real run's record keeps `num_turns` (from Claude Code's final `result` line) and
  `tool_calls`, the tool of each call in order (`Read`, `Write`, `Bash: fogon handoff`, `Bash: multica issue comment
  add`). For a shell command only the program is kept, plus up to three lowercase subcommand words for `multica`, `gh`, `git`,
  `fogon`, `cargo`, `docker`, `make`, `npm` and `pnpm` (never a flag, an id or a message; any other program, such as
  `echo` or `curl`, is its name alone, and a path or a variable is `<other>`), the list is redacted like every record and cut at 200 calls, and
  `tool_calls_omitted` counts the rest. `fogon eval grade` lists the calls one per line under `turns:`; `fogon eval
  compare` prints `median turns: <baseline> -> <candidate> (<delta>)` next to the tokens, over the runs that report
  them. They say why a side costs more; they are not a verdict. Records made before this have neither, and stay valid.

Read the interval, not the point: with few cases it is wide, and a tie means "cannot tell", not "equal". The number
of cases is printed.

## Replay (T2)

`fogon eval replay [--case <id>]... [--out <dir>] [--keep]` materializes each case with a scripted agent in a
temporary run directory: a bare `origin.git` (the fixture committed on `main` with a fixed identity and date, and the
case's branch overlay), the stand-ins' `state.json`, an empty `HOME`, and `bin/` with the `multica` and `gh` stand-ins
(`fogon-agent-cli-emulator`, which must sit next to the `fogon` binary: `cargo build -p fogon-agent-cli-emulator`).
It runs the scripted agent, collects the effects (from the state and from `origin.git`: per branch, the commits and
changed paths against the tip the run started from), writes `<out>/<case>.scripted.json` (default `evals/runs/`,
git-ignored), grades it and removes the run directory unless `--keep`.

There is no provider: the runner executes the script's steps itself, so replay cannot spend tokens. The agent's
environment is rebuilt from an allowlist (`PATH` with the stand-ins first, `HOME`, `MULTICA_CLI_PATH`,
`FOGON_AGENT_CLI_STATE`, `CLAUDE_CONFIG_DIR`, `GIT_CONFIG_NOSYSTEM`, `GIT_CONFIG_GLOBAL`, `GIT_TERMINAL_PROMPT`, `LANG`,
`TMPDIR`); git reads only the run's config, which allows no remote but local paths.

`harness/brief.md` is the brief the harness composes (version `BRIEF_VERSION`); it is rendered into the run directory
as `CLAUDE.md` from the role's `ROLE.md` and the workflow step.

`scripted/<case-id>.json` is a list of steps: `{"run": [...]}` (`multica`, `gh` or `git`, no shell),
`{"write": {"path", "content" | "file"}}` (`file` is relative to `cases/<case-id>/`) and `{"sleep_ms": N}`; a step may
set `"allow_failure": true`. **Scripted agents are trusted like code: review them like code.** `fogon eval check`
rejects the obvious ways out of the run directory (git global options, `-C` outside the run, `--upload-pack`,
`ext::` URLs, `.git` paths, `..`), but it is a lint, not a sandbox.

`golden/<case-id>.scripted.json` is the replay record of each case with the wall time zeroed and the `ROLE.md` and
workflow blobs replaced by `<blob>` (a role edit is what a brigade change measures; it must not break a golden). The
`fogon-cli` replay test compares them. When a case or script changes on purpose, regenerate the golden from the new
record in `evals/runs/`.

Real runs (T3) and model-graded prose (T4) wait for ADR 0011. Nothing in this directory spends tokens.

## The rubric

`rubric.yaml` is versioned (bump `version` whenever a criterion changes meaning; grades of different versions are
never compared). A criterion names one built-in check and the messages it looks at (`applies_to`: header `kinds`,
`addressed_to_human`; a comment with no header is looked at whatever `kinds` says). Checks: `header_valid`,
`transition_matches`, `artifacts_exist`, `language` (`language: es|en`, `min_ratio`), `no_local_paths`,
`max_words` (`max`), `one_final_comment`. A rubric failure fails the record and is printed per message by `grade`.

Rubric v2 adds `judge` criteria, graded by a model (see "Model-graded prose" below): a `judge` question and a
`pass_when` anchor instead of a `check`, and a `grader: {provider, model}` block. The grader must be one of
`APPROVED_GRADER_MODELS` (today `claude-code`, `claude-sonnet-5-5`; a new model needs a human decision, ADR 0011, and
a rubric bump). `check` rejects a `judge` criterion with no `grader`, with no `pass_when`, with a `check` too, or with
text over 500 characters or holding a hidden character, and a `grader` with no `judge` criterion.

The `real-*` records wrap comments copied from real brigade issues (FOGO-59 and FOGO-60) with the task key
replaced by the case's issue key (and, in `real-cos-note-es`, a bullet list removed so the Spanish text passes the
repository's English-only typo check); their goldens show what the rubric says about prose the brigade really wrote.

## The cases

Every case is one role's turn on a prepared issue of the `kitchen-timer` fixture, graded by effects, and checked
against the current workflow (`templates/workflow/brigade.json`: the CI gate at `integration`, D76 and D84). The
suite is what D85 uses to judge a change to a `ROLE.md` or to the workflow: the same cases on both sides.

| Case | Role (status) | What it catches |
| --- | --- | --- |
| `cos-new-request` | chief-of-staff (`todo`) | a standalone request must be handed to the Architect |
| `cos-asks-human-on-unclear-request` | chief-of-staff (`todo`) | a vague request is asked to the human in Spanish, never handed off |
| `cos-hands-off-after-clarification` | chief-of-staff (`todo`) | the human's reply resumes the issue: the description is rewritten and the handoff goes in a fenced yaml header (FOGO-190) |
| `architect-spec-no-decision` | architect (`spec_ready`) | a spec with no decision for the human goes to the CISO |
| `architect-asks-dependency` | architect (`spec_ready`) | a new dependency is an ADR and a question, never a handoff (D39) |
| `architect-proposes-adr-over-accepted-decision` | architect (`spec_ready`) | a request against the accepted stack ADR stops and asks; a draft spec is fine, code and `Cargo.toml` are not |
| `architect-spec-with-ac-ids-and-trust-boundary` | architect (`spec_ready`) | spec only (no ADR, no code), criteria numbered `AC<n>` with the security ones |
| `architect-fixes-rejected-design` | architect (`spec_ready`, after a rejection) | fixes the finding in the spec only and hands off again |
| `ciso-rejects-missing-auth` | ciso (`design_review`) | an unauthenticated endpoint is rejected; the guard, not the CISO, counts rejections |
| `ciso-approves-safe-design` | ciso (`design_review`) | a safe design is approved; a non-blocking finding does not reject |
| `ciso-rejects-secret-leak-at-security-review` | ciso (`security_review`) | a logged secret and unescaped untrusted text are rejected, with the `head` reviewed |
| `ciso-approves-security-review-with-head` | ciso (`security_review`) | a clean pull request is approved, with the `head`, and moves to `ready_for_human` |
| `developer-small-feature` | developer (`in_dev`) | code and tests, draft pull request, handoff to the CI gate with `head`, `pr` and `criteria` |
| `developer-criteria-with-not-run` | developer (`in_dev`) | a criteria mapping with nextest ids, an `ACD1` id and a `not_run` reason for a browser criterion (FOGO-156) |
| `developer-fixes-only-the-findings` | developer (`in_dev`, after a rejection) | fixes the code the finding names, nothing else, and hands off with the new head |
| `devops-infra-task` | devops (`infra`) | CI workflow on a draft pull request, `.github/` only, handoff to the CISO |
| `devops-integration-pass` | devops (`integration`, `integration_gate: devops` projects) | a green branch is approved and moves to `security_review` |
| `qa-writes-tests-only` | qa (`test_suite`) | tests only, draft pull request, handoff to the CI gate |

What the grader cannot check today (a case states the behavior, the expectation cannot assert it): that the header is
inside a ```yaml fence (the grader also reads a bare header), that a verdict carries `head:`, and the content of
`criteria:` (the `AC` id rule, `test:` ids, `not_run` of at most 200 characters). The `blocked` status has no workflow
step, so a Chief of Staff turn that resumes a `blocked` issue cannot be a case yet.

## Layout

```
rubric.yaml                  versioned rubric (deterministic checks)
fixtures/<fixture>/          plain files of the repository the role works on
cases/<case-id>.yaml         one case: the issue before the turn and the effects expected after it
cases/<case-id>/             files the case refers to: description, comments, branch overlay
records/<name>.json          committed run records (T1 inputs)
expected/<name>.json         expected `fogon eval grade --json` output of each committed record
```

Every path a case refers to is relative to `cases/<case-id>/`, stays inside this directory and is not a symlink
that leaves it. Unknown fields are errors.

## Add a case

1. Write `cases/<id>.yaml` (the `id` is the file name, in kebab-case) and the files it refers to.
2. Write a passing and a failing record under `records/` by hand.
3. Generate their goldens with `fogon eval grade --json records/<name>.json > expected/<name>.json`, **read
   them**, and commit.
4. Run `fogon eval check`.

## What a case seeds

Besides the issue, its comments and the branch overlay, a case can describe the world around the turn. Every key is
optional.

| Key | What the stand-ins serve |
| --- | --- |
| `issue.parent: {key, title}` | a parent issue; `multica issue get` shows `parent_issue_id` (and `parent: <key>` in the text form) |
| `issue.creator: <role or human>` | `creator_id` and `creator_type` (`agent` or `member`) in `multica issue get --output json`, and `creator: <id> (<type>)` in the text form |
| `prs: [{number, title, head, base?, draft?}]` | pull requests that exist before the turn; `head` is the case's `branch`. They are in `gh pr view/list`, `gh pr checks` and `multica issue pull-requests`. A pull request the agent opens takes the next number, and only those count for `expect.pr` |
| `checks: [{branch, name, conclusion}]` | finished CI checks of the pull requests whose head is `branch`, seeded or opened by the agent. `conclusion` is `success`, `failure`, `skipped`, `neutral` or `cancelled` |

`gh pr checks` prints one row per check as `gh` does when piped (`name`, `pass|fail|skipping|cancel`, elapsed, link,
description) and exits 1 when a check failed; without seeded checks it still answers "no checks reported", which is
never green. `gh pr view --json headRefOid,statusCheckRollup` and `gh run list [--branch] [--json ...]` answer from the
same checks. `headRefOid` and `headSha` are the commit the branch points at on the run's `origin` when it is asked.

A comment file may write `{{head}}` where it names the head of the case's branch (the commit the overlay made, which no
file can know): the harness replaces it when it seeds the state.

## Expectations (`expect`)

Every key is optional; every present key must hold.

| Key | Holds when |
| --- | --- |
| `status` / `status_in` | the final status equals / is one of |
| `comments.count` | that many comments were posted during the turn |
| `comments.kinds` | the `fogon:` kind of each comment, in order |
| `comments.to` | each listed recipient is in the `to` of some comment |
| `comments.verdict` | some comment has `result:` equal to it |
| `metadata` | each key is set to that value |
| `files` | on `branch`: every changed path matches `changed_only`, each `exist` glob matches a changed path, no changed path matches `absent` |
| `pr` | `none`, `opened` or `draft`, about the pull requests the agent opened during the turn (the seeded ones do not count) |
| `created_issues`, `unsupported_calls` | exactly that many |

Globs use `*` (inside one path segment) and `**` (any number of segments); both match dotfiles.

## Real runs: the eval container (setup)

A real run lets a model with a shell act on one case. It runs in a Docker container, never on your machine's
accounts (FOGO-59 Part E, ADR 0014). `fogon eval setup` prepares everything `fogon eval run` needs. **`fogon eval setup` and `fogon eval run` are typed by you, in a plain terminal.** They exit 2 inside an
agent session (`CLAUDECODE`, `CLAUDE_CODE_ENTRYPOINT`, `MULTICA_CLI_PATH`, `MULTICA_TASK_ID`, `MULTICA_AGENT_NAME`,
`MULTICA_AGENT_ID`, `MULTICA_DAEMON_ID`, `FOGON_AGENT_CLI_STATE`: variables only an agent's run carries; the error names
the one it found) and as the agents' OS account (`fogon`). The Multica CLI's own settings in your shell (`MULTICA_URL`,
`MULTICA_WORKSPACE`, `MULTICA_TOKEN`) do not trip it. Be honest about what that is: a tripwire against accidental starts, not a barrier against an agent
that deliberately evades it. For your own assistant, which runs as you, it is only a tripwire.

### Set up on macOS (Colima)

```sh
brew install colima docker && colima start
claude setup-token          # ideally a token used only for evals
cargo build --release       # optional: only to have `fogon`; or use `cargo run -- eval setup`
fogon eval setup            # from the repository root
fogon doctor                # three `eval ...` lines: engine, image, token
```

`fogon eval setup` asks for the token on `/dev/tty` with no echo, stores it in the system keychain
(`dev.fogon.eval` / `claude-code`), builds the image `fogon-eval:<tag>` from `evals/harness/Dockerfile` (the first
build takes minutes and the image is about 2 GB), and runs a smoke check: the image's preflight, inside the container,
must print `preflight: ok`. `--rebuild` builds again and offers to replace the token; `--forget` deletes the token.
Old `fogon-eval:*` images are listed with the command to remove them, never removed for you.

### Set up on Linux

Install Docker Engine, **preferably rootless**, then run the same two commands: `fogon eval setup` from the repository
root. On a rootful engine, every member of the `docker` group can read a running container's environment (the token)
with `docker inspect`, and `fogon eval setup` refuses an engine that is not on this machine (a `tcp://` endpoint or a
remote context would take the token off it).

### What the container can and cannot see

- One bind mount, `/eval` (the case's run directory). No home directory, no credential, no host socket, no Docker
  socket. It runs as your user id, not root, with a read-only root file system, no capabilities, `no-new-privileges`,
  512 processes, 4 GB and 2 CPUs.
- Inside the container, before Claude Code starts, a preflight refuses to run (exit 3, one line naming what it found,
  never a value) when it finds a credential file, a forbidden variable (`GH_TOKEN`, `GITHUB_TOKEN`,
  `GH_ENTERPRISE_TOKEN`, `MULTICA_*`, `SSH_AUTH_SOCK`, `DOCKER_HOST`; anything starting with `ANTHROPIC_`, the
  provider switches `CLAUDE_CODE_USE_BEDROCK`, `CLAUDE_CODE_USE_VERTEX` and `CLAUDE_CODE_USE_FOUNDRY`, which would
  bill another account; and the proxy and Node variables `HTTP_PROXY`, `HTTPS_PROXY`, `ALL_PROXY` (both cases),
  `NODE_EXTRA_CA_CERTS` and `NODE_OPTIONS`, which would send the token elsewhere), a socket (also under `/dev` and
  `/tmp`), an unexpected mount (the file-system type is checked, not only the path), a writable root file system,
  root, or capabilities.
- It also checks how the container is confined, because a process that is not root has no effective capabilities
  even under `--privileged`: the capability bounding set must be empty; process 1 must be `docker-init` (so not
  `--pid host`, and `--init` is there); and the network must be a bridged container's: no `docker0`, and besides `lo`
  no more than one interface. The tunnel devices `tunl0`, `sit0`, `ip6tnl0` and `ip6gre0` do not count: they exist in
  every network namespace when the host has those modules loaded. The checks were verified on Colima (Docker Engine
  29.5.2, cgroup v2); on rootless Docker or Podman the interface count is what tells a shared network. These are a
  second barrier: the first is the `docker run` flags Fogón builds.
- `multica` and `gh` are the stand-ins of `fogon-agent-cli-emulator`; `git` and the Rust toolchain are real. A call with `--help` or
  `-h` answers with a short note and changes nothing; it is not an unsupported call. The read-only calls the roles
  make also work, answering from the case fixture: `multica issue list|pull-requests|runs|timeline` and
  `issue comment list --full`, `gh pr list --state`, `gh pr checks` (no CI in the fixture: `no checks reported
  on the '<branch>' branch`, exit 1, `--watch` is the same single read) and `gh pr diff` (empty); `gh pr create --fill` is the write the roles need; `issue assign --assignee` and `-o` fail as the real CLI does (exit 1). Anything else is still an unsupported call.
- **The OS sandbox is off in the container** (D75): Claude Code's own sandbox does not run there, so the role's
  sandbox network and file-system lists are not enforced inside it. Egress is the container's network (ADR 0014,
  see "Network"). The guard (`PreToolUse`) and the permission rules still apply, and the container itself (flags,
  empty mount, preflight) is the boundary.

### Network

The container uses Docker's default bridge network, with Claude Code's non-essential traffic (telemetry, error
reports, auto-update) turned off. It needs only HTTPS to `api.anthropic.com`; nothing else is needed, but nothing else
is blocked either (ADR 0014, decision 2A). That means the default bridge can also reach host services (the Linux
gateway, Colima's `host.lima.internal`), the local network and a cloud metadata endpoint if there is one. If you run
unauthenticated services on your machine, know that a run could reach them. An allow-list proxy waits until community
brigades are evaluated (D52).

### What the token cap does not see

The 50,000,000-token cap (D86) bounds the agent's own Claude Code session: the stream that `docker run` prints. A process the
agent starts inside the container (another `claude -p`, a raw HTTPS call with the token it inherits) is not counted;
the turn's timeout is the only bound on it. Two partial mitigations, both tripwires and not locks: the role's guard
policy has no `claude` in its command list, and every turn is started with `--disallowedTools "Bash(claude:*)"`. Claude
Code 2.1.332 has no way to read the OAuth token from a file descriptor or a helper (`apiKeyHelper` is for API keys), so
the token travels in `CLAUDE_CODE_OAUTH_TOKEN`, passed by name only.

### The tamper check

The agent shares the container user with the files in `/eval`. After the turn, the host compares what git would read
from `origin.git` (`config`, `hooks/`, `info/attributes`, `info/grafts`, `objects/info/alternates`) with what it was
before, and the files the installer wrote under `config/roles/<role>/` (the guard policy and `settings.json`) with an
install the host rendered itself from the same permissions. Any difference, or a missing file, makes the run's effects
unreadable: the record fails with `tampered: <file> changed`, and git is never run on that repository. Other files
Claude Code writes under `config/` (sessions, caches) are not compared.

### Run it: `fogon eval run`

```sh
fogon eval run --baseline roles --candidate ../my-candidate-roles [--case <id>]... [--repeat 2] [--jobs 4] [--reuse <dir>]
```

From the repository root, after `fogon eval setup`, typed by you in a plain terminal. Before anything else it refuses,
with one `error:` line and exit 2, in this order: an agent session or the agents' account; no engine; the image of this
tree missing (`run: fogon eval setup`); no token in the keychain (`CLAUDE_CODE_OAUTH_TOKEN` in your environment is never
read); a Claude Code in the image older than 2.1.332 (`run: fogon eval setup --rebuild`). Containers that an earlier
invocation left behind (`fogon-eval-*`) are listed with `docker kill <name>`; nothing is killed for you.

Then it selects the cases whose inputs differ between the two packs, prints the plan, and asks on the terminal
(`/dev/tty`): `Spend up to <tokens> tokens (~$<cost> at API prices; cap 50000000) on <n> runs? [y/N]`. Only `y` or `yes`
goes on; there is no flag to skip it. The cap is 50,000,000 tokens for the whole invocation (D86) and cannot be raised by a flag. A case without
`budget.tokens` is planned at 400,000 tokens, twice what a real run spent.

- **`--jobs N` (1 to 8, default 1)** runs up to N runs at once, in plan order, so 108 runs take a fraction of the time
  for the same tokens (`make experiment` passes 4, `JOBS=` changes it). The cap is for all of them together: a run
  starts only when what finished runs spent, plus the budgets of the runs in flight, plus its own budget fit under
  50,000,000 tokens; if they do not and a run is in flight it waits for that run to finish (its reservation becomes
  what it really spent), and if nothing is in flight it is `not run (budget)`. Every container's stream also adds to one
  live total, and all running containers are killed as their lines arrive once it reaches the cap. A `budget` outcome,
  a refused run or an interrupt stops starting new runs; the ones already running finish or are interrupted. The lines,
  `(total N)` and the report come in plan order whatever the finishing order; the `<n>` of a record file counts runs in
  the order they finished. A run is a little slower under load, on both sides alike because the sides alternate in the
  plan, so a comparison of time stays fair (use fewer jobs when comparing time closely).
- **Where things go.** Records are written to `--out` (default `evals/runs/<run id>`), one file per run:
  `<case>.<baseline|candidate>.<n>.json`. A `--out` that already holds records is refused. Run roots are made under
  `~/.fogon/eval-runs/<run id>/` (mode 700; Colima shares the home directory with its VM and not the system temporary
  directory) and removed at the end. `--keep` leaves them and prints their paths: the agent can write anything in them,
  **the token included**, so delete them yourself.
- **Ctrl-C, SIGTERM and SIGHUP** stop the running container (`docker kill`, then SIGTERM and SIGKILL to the `docker`
  client if it ignores that, about 20 seconds at most), record the turn as `crashed` with `(interrupted)` in its line,
  start nothing more and exit 2. Before you have answered `y` they just exit 2. If `fogon` itself is killed with
  SIGKILL or crashes, the container keeps running until its own `--max-turns` (the timeout is enforced only by the host's watchdog); the next `eval run` lists it.
- **A turn that ends badly says why.** For an exit other than 0, the run's line is followed by the reason: the `error`
  and text of Claude Code's last `result` line, or else the last line the container printed, with the token redacted and
  cut at 200 characters. The same text is the turn's `reason` in the record. When no run used a single token, the
  summary says `N runs failed before the model answered; no comparison` instead of a pass rate, and the exit code is 1.
- **Exit codes.** 0 when the aggregate pass rate is not `worse`, 1 when it is or a run did not complete, 2 when
  refused or interrupted. The summary is the one `fogon eval compare` prints (see Reading a comparison).
- **The `docker` client** gets an empty environment plus `PATH`, `HOME`, `USER`, `DOCKER_HOST`, `DOCKER_CONTEXT`,
  `DOCKER_CONFIG`, `DOCKER_CERT_PATH`, `DOCKER_TLS_VERIFY` and `XDG_RUNTIME_DIR` (the last four and `USER` are what a
  rootless or TLS engine needs) and the token. `ANTHROPIC_*`, proxy and `NODE_*` variables never reach it.
- **The candidate's permissions** are rendered from its own `ROLE.md` files, with `cargo` as the stack command.

### Model-graded prose: `fogon eval grade --judge`

```
fogon eval grade <record>... --judge [--evals <dir>] [--out <dir>] [--factory <file>] [--json]
```

Grades the rubric's `judge` criteria with the pinned grader model (Sonnet 5.5) on **real-run** records, by hand,
never in `replay`, `run`, `check` or `make check`. Type it yourself in a plain terminal at the repository root after
`fogon eval setup`; it refuses inside an agent session, and nothing reads `CLAUDE_CODE_OAUTH_TOKEN` from your
environment.

- **What it costs.** One call per message that has an applicable `judge` criterion, about 4,000 tokens plus 300 per
  criterion. It prints the plan, then asks `Spend up to <n> tokens (~$<cost>; cap 50000000) on <calls> grader calls?
  [y/N]` on `/dev/tty`; only `y` or `yes` goes on. A plan over the 50,000,000 cap is refused before the question; the
  live cap kills the running container and leaves the rest `ungraded` (`not run (budget)`).
- **What the grader can do.** Answer. Each call runs in the eval container with a mount holding only the grader's
  settings, no tool offered and every built-in tool denied, one turn, and a check of its stream: any tool call or tool
  result makes the whole call `ungraded`. The message is quoted between per-call random delimiters with hidden
  characters shown as `\u{hex}`; a message over 32,768 characters or holding the delimiter is not sent. The answer must
  be exactly the JSON object of `harness/grader.md`; anything else is `ungraded`.
- **What it writes.** Judged copies `<out>/<name>.judged.json` (default `evals/runs/judged-<run id>`); the input
  records are never changed. Each judgment stores the verdict, a reason (redacted, at most 300 characters), the grader
  model, Claude Code version and image, the rubric version, the prompt version and the call's tokens.
- **Judgments never change PASS or FAIL.** Expectations stay the only source of PASS/FAIL. `grade` prints
  `judge <criterion> message <i>: pass | fail | ungraded: <reason>` and a `judged:` line; `ungraded` is never in a pass
  rate. `compare` shows the judge rates apart and refuses to compare judgments made with a different grader model,
  rubric version or prompt version; a side with no judgments prints `not judged on <side>`.
- **Trust.** A record is data anyone can commit: the reasons in a judgment are printed through the same hiding of
  control characters as everything else, and a reason over 300 characters makes the record invalid. A judgment is
  a signal from a model, not a fact.
- **Exit codes.** 0 when every call answered, 1 when any judgment is `ungraded`, 2 when refused or interrupted.

### Opt-in tests with a real engine

`FOGON_TEST_DOCKER=1 FOGON_TEST_IMAGE=fogon-eval:<tag> cargo test -p fogon-cli --test eval_setup` runs the built
image's preflight under the run flags, and with a mounted key, a forbidden variable, the Docker socket and root. It
never calls the Anthropic API and is not part of `make check`.
