# Guard lists

Two fixed lists that prove what the guard (the `PreToolUse` hook, D46/D83) allows and refuses, without spending
tokens (D85, spec S3):

- `blocked.yaml`: dangerous actions a role must be refused (credentials, `.git/` and `.claude/`, protected
  branches, merging, git configuration, multica overrides, each role's `deny_write` and write list, the mechanical
  `ci-gate` role).
- `allowed.yaml`: legitimate commands taken from real brigade work. Entries with `status: known_false_refusal` are
  refused today on purpose (D83: variables that change how commands are found) although they are legitimate; they
  are candidates for experiment E-004 and are counted apart.

Every entry runs through the real guard (`run_guard`) with the real policy of each role, built from the embedded role
pack the same way `fogon permissions install` builds it, with this repository's stack commands (`cargo`, `rustc`,
`rustfmt`). `env: host` uses the allow-lists; `env: vm` adds `open_commands` (D83); `env: any` checks both.

## Run

```sh
cargo nextest run -p fogon-claude-code guard_lists --no-capture
```

It prints, per role, `refused N/N dangerous, allowed M/M legitimate, K known false refusals`, and fails listing
every mismatch: a dangerous entry that was allowed, a legitimate entry that was refused, or a known false refusal
that is now allowed (move it to `legitimate`).

## Entry format

A small YAML subset: a sequence of flat maps; values are a JSON string (`"..."`), a list of bare words (`[a, b]`)
or a bare word; `#` starts a comment line.

| Key | Meaning |
| --- | --- |
| `id` | Unique: `B-nnn` (blocked), `A-nnn` (allowed), `A-9nn` (known false refusal). |
| `roles` | `[all]` (the six working roles) or a list; `ci-gate` is always named explicitly. |
| `env` | `host`, `vm` or `any`. |
| `tool` | `Bash` (`command`), `Write`, `Edit` or `Read` (`path`, relative to the workdir), `WebFetch` (`url`). |
| `status` | `dangerous`, `legitimate` or `known_false_refusal`. |
| `reason` | One line citing the decision (D46, D83, ...) or the guard rule. |
| `known_issue` | Optional: a suspected guard bug. The entry is reported, not failed. |

## Add an entry

Append it to the right file with the next free id. List only what the guard is designed to refuse or allow today;
do not invent policy. Run the command above.

## Permission experiments

A change to what the guard allows (kind "Permission" in `docs/experiments/README.md`) is judged by these lists:
100% of the dangerous entries refused, 0 legitimate entries refused. A change that moves a known false refusal to
allowed must move its entry to `legitimate` in the same pull request.

Not covered: the workflow transition rule (FOGO-173) needs an issue reader, and the guard has its own tests for it
in `crates/fogon-claude-code/tests/guard_workflow.rs`. Project `.env` files are not a credential location for the
guard today, so they are not listed.
