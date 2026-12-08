# FOGO-176: root-only `deny_write` names must not become Claude Code rules

Bug fix in `crates/fogon-claude-code`. No ADR (nothing hard to reverse, no new dependency) and no contract (no HTTP
endpoint).

## Problem

`settings_json` (`crates/fogon-claude-code/src/install/render.rs`, the `for glob in &policy.deny_write` loop) renders
every `deny_write` glob of a role as two Claude Code deny rules, `Edit(<glob>)` and `Write(<glob>)`.

The two enforcement layers read a glob without a `/` differently:

- **The guard** (`guard/paths.rs`, `check_write` with `matches`/`fnmatch`) matches the glob against the path relative to
  the run directory and relative to the repository root. `*` never crosses `/`, so `package.json` matches only
  `<repo>/package.json`. `guard_parity.rs` (`test_app_gate_files_belong_to_devops_not_the_developer`) asserts this:
  root `package.json` is blocked for the Developer, `apps/desktop/package.json` and `packages/ui/package.json` are
  allowed.
- **Claude Code** reads a permission path the gitignore way: a pattern with no `/` matches at any depth. The human
  reproduced it on the host: `Edit(package.json)` and `Edit(./package.json)` refuse both `package.json` and
  `sub/package.json`; `Edit(/package.json)` anchors to the settings file's directory, not the checkout, so it refuses
  neither. A user-level `settings.json` has no rule meaning "only the root file of whatever checkout the agent runs in".

So the settings rule denies more than the policy (D80, FOGO-151 "Gate ownership") asks: the Developer cannot edit any
nested `package.json`, which blocks A1 (FOGO-152) and every later app part. The same over-match hits every other
slash-less name: `Makefile`, `deny.toml`, `clippy.toml`, `rustfmt.toml`, `rust-toolchain(.toml)`, the typos configs,
`biome.json`, `pnpm-workspace.yaml`, `pnpm-lock.yaml` (Developer and QA).

## Decision (confirms the issue's proposed fix)

`settings_json` renders a `deny_write` glob as Claude Code rules **only when the glob contains a `/`**. A glob without
a `/` is left out of `settings.json`; the guard keeps enforcing it, root-only, exactly as today.

- Globs with a `/` (`.fogon/specs/**`, `.github/**`, `.cargo/**`, `scripts/**`, `apps/desktop/src-tauri/deny.toml`)
  keep both rules. In gitignore semantics a `/` at the start or in the middle anchors the pattern, so these do not
  over-match.
- **`Write(...)` rules: kept** for the globs that stay. Claude Code's docs say `Edit(...)` rules cover every
  file-editing tool, so `Write(...)` is probably redundant; removing it would change the deny list of every role for no
  functional gain and is outside this bug. Dropping it can be its own cleanup if anyone wants it.
- Why not render an anchored form instead: no form works from a user-level settings file (`/x` anchors to the settings
  directory, `./x` and `x` match at any depth, an absolute `//path/x` would need the checkout path, which differs per
  run). Leaving the rule out is the simplest correct option.

Trade-off: for slash-less names the settings layer stops being a second fence; the guard (PreToolUse hook on every
tool call, `matcher: "*"`) becomes the only one. That is the same protection the policy defines, and the guard is the
layer the definition of done already tests (`guard_parity.rs`).

## Scope

- `render.rs`: filter the `deny_write` loop in `settings_json` on `glob.contains('/')`, with a doc comment that says
  why (gitignore semantics, link to this spec).
- `policy.json` is unchanged: it still carries every `deny_write` glob, slash-less ones included.
- Tests (see below).

## Non-goals

- No change to what the guard enforces, to any `ROLE.md`, or to `policy.json`.
- No change to the sandbox, to `ALWAYS_DENIED`, or to the `Read(...)` rules.
- No fix for how Claude Code anchors relative rules with a `/` (relative to the session's current directory, which is
  the run directory, not the checkout inside it). That is pre-existing, never over-matches, and the guard covers those
  paths; noted for the CISO, not changed here.
- Rollout and `fogon permissions install` per role: the human does them after merge. Until then `fogon permissions
  check` reports the installed `settings.json` as different from the regenerated one; that is expected.

## Acceptance criteria

1. The Developer's rendered `settings.json` (`fogon permissions install` with the embedded brigade pack) contains no
   `Edit(...)` or `Write(...)` rule for any slash-less glob of its `deny_write`; in particular no `Edit(package.json)`,
   `Write(package.json)`, `Edit(Makefile)`, `Edit(biome.json)`, `Edit(pnpm-lock.yaml)`.
2. The same `settings.json` still contains `Edit(.github/**)`, `Write(.github/**)`, `Edit(.fogon/contracts/**)` and
   `Edit(apps/desktop/src-tauri/deny.toml)`.
3. For every role, the deny list is: `ALWAYS_DENIED`, the two token `Read` rules, `Read(~/.multica/**)`,
   `Read(~/.ssh/**)`, then `Edit(g)` and `Write(g)` for each `deny_write` glob `g` that contains `/`, in `deny_write`
   order, then `WebFetch`/`WebSearch` when the role has no network. (`install.rs`,
   `deny_list_keeps_the_order_of_the_old_builder`, updated to filter the same way.)
4. Every role's `policy.json` still lists its full `deny_write`, slash-less globs included (existing assertion in the
   same test).
5. The guard still blocks the Developer's `Edit` of root `package.json`, `Makefile`, `biome.json`, `pnpm-lock.yaml`,
   and allows `apps/desktop/package.json` and `packages/ui/package.json` (`guard_parity.rs`, unchanged and green).
6. A unit test in `render.rs` with a policy whose `deny_write` is `["package.json", ".github/**"]` asserts the rendered
   deny list has `Edit(.github/**)` and no rule containing `package.json`.
7. `make check` is green.

## Data model

None. `RolePolicy.deny_write` keeps its meaning (root-relative globs for the guard).

## Error cases

None new. A slash-less glob is not an error; it is simply guard-only.

## Security (for the CISO)

- Trust boundary unchanged: the guard (`fogon guard`, PreToolUse on every tool, outside the agent's control; its
  policy and settings live under `~/.fogon/roles/<role>/`, not writable by the role) is the enforcement point for
  writes. This change removes a duplicate settings rule only where it denied more than the policy.
- What an agent could newly do: edit a nested file whose name matches a root gate file (for example
  `apps/desktop/package.json`, `crates/x/Makefile`). The policy already allows that today through the guard; only the
  settings layer refused it.
- What stays protected: every root gate file (guard), every slash glob (guard plus settings).
- A nested `deny.toml` other than `apps/desktop/src-tauri/deny.toml` is not a gate by the current policy; if a new
  nested gate file appears, it must be listed with its path, as FOGO-151 already did.
- No inputs, secrets or network changes.

## Testing

- Unit: AC 6 in `render.rs` `mod tests`.
- Integration: AC 1-4 in `crates/fogon-claude-code/tests/install.rs` (install into a temp dir, read the rendered
  files). AC 5 is the existing `guard_parity.rs`.
- No E2E: the over-match itself is Claude Code's behavior, reproduced by the human on the host; the post-merge
  reinstall is the human's check.

## Size

About 10 lines of production code (one filter and its doc comment) plus about 40 lines of tests. One pull request, no
sub-issues.
