# Guardrails

Guardrails are the rules the platform enforces around the runs of an agent or a project, whatever the agent was told
(S8, D138). They are config, not instructions: the agent cannot talk its way past them. This page covers the config
layer (T4.1): the shape, the validation, how an agent's and a project's rules merge, and what is enforced today.

## What is enforced today

| Field | Today |
| --- | --- |
| `limits.minutes`, `limits.tokens` | **Enforced.** They fold into the limits the runtime already enforces (the run is cut at 120 % with `limit_exceeded`). |
| `commands` | Carried to the run, **not yet enforced**: the guard checks them in a later task. |
| `network` | Carried to the run, **not yet enforced**: the egress policy (S7) uses it in a later task. |
| `pr` (`max_lines`, `protected_paths`) | **Enforced** when the agent links a pull request (see [Pull request rules](#pull-request-rules)). |
| Skipping hooks (`--no-verify`) | **Enforced** for every agent, with or without guardrails (see [Hooks stay on](#hooks-stay-on)). |
| `before_start`, `before_done` | Validated and stored, **not yet enforced** (run through the `Stop` hook, T4.2). |

Setting a field that is not enforced yet is safe, and it is what makes the later tasks need no new config. Until they
land, do not rely on `commands`, `network` or the scripts to stop anything.

## The shape

Everything is optional; an absent `guardrails` and `guardrails: {}` mean none.

```yaml
guardrails:
  commands:
    allow: ["git", "cargo", "make"]           # when not empty, only commands that match one
    deny: ["git push --force", "rm -rf"]      # never run; beats allow
  network:
    allow: ["github.com", "*.crates.io"]
  limits:
    minutes: 60
    tokens: 800000
  pr:
    max_lines: 400
    protected_paths: [".github/**", "Cargo.lock"]
  before_start: ["make deps"]
  before_done: ["make check"]
```

### Patterns

- **A command pattern** is plain words: `git push`, `rm -rf`, `npm publish`. It matches a command whose first words are
  those, word by word (`git push` matches `git push --force origin main`, not `git pull` or `git pushy`). Words use
  letters, digits and `. _ / : = @ % + , -`; shell syntax (`; | & $` quotes, `*`) is not a pattern. At most 200
  characters and 16 words. How a compound command (`a && b`) is split before matching is the guard's job and lands with
  its enforcement.
- **A host pattern** is a name (`github.com`) or a wildcard (`*.npmjs.org`) with at least two labels after the
  `*.`, so `*.com` is refused. A wildcard matches subdomains, never the bare domain. No URL, path, user or port:
  allowing a host allows every port. Case is folded to lower.
- **A path pattern** is a glob relative to the repository (`.github/**`, `migrations/`): no leading `/`, no `..`, no
  empty segment, no `\`.
- **A script** is one line of at most 500 characters.
- A list has at most 200 entries; `minutes`, `tokens` and `max_lines` are at least 1 (leave them out for no ceiling).

A bad value is refused where it enters (the API, `fogon apply`, a template file) and the message names the field and
the value, for example `guardrails.network.allow[1]: invalid host pattern "https://evil.example/x": it is a host name,
not a URL or a path`.

## Pull request rules

When the agent calls `link_pr`, the orchestrator reads the pull request from GitHub (`gh`, additions, deletions and the
path of every changed file) and checks the run's merged `pr` rules:

- `max_lines`: additions plus deletions may not exceed it.
- `protected_paths`: no changed file may match one of the globs. `*` is any run of characters inside one path segment,
  `?` one character, `**` any number of segments; a pattern that names a directory (`migrations`, `migrations/`)
  covers everything under it. The match is anchored at the repository root and keeps case, so write `**/*.lock` for a
  lock file at any depth. A renamed file counts under its old and its new path.

A pull request that breaks a rule is **not linked**. The tool answers an error the agent can read, for example
`pull request not linked: it changes 125 lines (80 added + 45 deleted), over the 100 that guardrails.pr.max_lines
allows`, or `...it touches protected paths: .github/ci.yml (guardrails.pr.protected_paths ".github/**")`. The runtime records that tool result in the run's events, so the run log shows why. The agent may push a smaller change and link that one.
When `pr` rules are set and the pull request cannot be read (no GitHub access, `gh` fails, more than 3,000 files), it
is not linked either: a rule that cannot be checked is not a rule that passed. Without `pr` rules nothing is read and
`link_pr` behaves as before. Linking a pull request that is already linked is not checked again.

## Hooks stay on

The guard blocks every way of skipping the repository's own checks (lint, tests, pre-commit), so they stay the
repository's to run:

- `--no-verify` in any `git` command (`git commit`, `git push`, `git merge`, ...), also abbreviated (`--no-ver`) or
  quoted, and `git commit -n`, alone or in a cluster of short options (`-anm "msg"`).
- `HUSKY=0`, `HUSKY_SKIP_HOOKS=...` and `SKIP=...` in front of a command.
- `git -c core.hooksPath=...` (also `-ccore.hooksPath=...`) and `git config core.hooksPath ...`, which were already
  refused as changes to git configuration.

Text inside a quoted word is not a flag: `git commit -m "fix --no-verify typo"` runs. The reason the agent reads is
`skipping the repository's hooks is not allowed: --no-verify`.

## One agent and one project: the merge

A project and an agent each have their own `guardrails`. A run gets the merge, taken when it is claimed:

- **Lists are unioned.** A `deny` of either layer binds; an `allow` of either layer adds to the allowed set. An empty
  `commands.allow` in both restricts nothing; a non-empty one in either restricts the run to the union.
- **Limits take the stricter value** (`minutes`, `tokens`, `pr.max_lines`): a ceiling never raises what the agent's
  own profile limit allows, only lowers it.
- **Scripts keep the order**: the project's first, then the agent's, without repeats.

The result has its lists sorted without repeats. `fogon apply` and the API store each layer as written (in that
canonical form), and the claimed task carries the merged result in its `guardrails`.

## Where to set them

- **A file**: `guardrails:` on an agent or a project in the file of `fogon apply -f` and `fogon export` (see
  [cli.md](cli.md)). An agent is owned whole, so one without the key has none; a project that leaves it out keeps what
  the orchestrator has, and `guardrails: {}` clears them.
- **The API**: `guardrails` on an agent (create, edit) and on a project (apply), in the contract
  `.fogon/contracts/orchestrator.yaml` (1.5.0, additive).
- **A template**: a file of `templates/agents/` may carry `guardrails:`; a new agent starts with them unless the
  request brings its own. The bundled `generic` template carries none.

### What the command guard cannot see

The guard reads the commands the agent runs. It cannot read a script the agent writes and then runs, a
`sh -c '…'` body where interpreters are allowed, or git plumbing that never runs hooks (`git commit-tree` with
`git update-ref`); the sandbox, the repository's CI and the reviewer are the backstops for those. The pull request
rules are checked when the PR is linked, and only for a PR of one of the project's GitHub repositories (any
other is refused while `pr` rules are set): a PR that grows afterwards is not checked again.
