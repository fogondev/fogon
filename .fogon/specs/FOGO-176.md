# FOGO-176: root-only `deny_write` names must not become any-depth Claude Code rules

Bug fix in `crates/fogon-claude-code`. No ADR (nothing hard to reverse, no new dependency) and no contract (no HTTP
endpoint).

Revision 2: reworked after the CISO's design review (`.fogon/reviews/FOGO-176-design.md`, F1 and N1-N3). The rendered
form now depends on one host experiment (section "Host verification") that only the human can run; the decision for
each outcome is written below so the Developer gets exactly one of them.

## Problem

`settings_json` (`crates/fogon-claude-code/src/install/render.rs`, the `for glob in &policy.deny_write` loop) renders
every `deny_write` glob of a role as `Edit(<glob>)` and `Write(<glob>)`.

The layers read a glob without a `/` differently:

- **The guard** (`guard/paths.rs`, `check_write` with `matches`/`fnmatch`) matches the glob against the path relative to
  the run directory and relative to the repository root. `*` never crosses `/`, so `package.json` matches only
  `<repo>/package.json`. `guard_parity.rs` (`test_app_gate_files_belong_to_devops_not_the_developer`) asserts this.
- **Claude Code** reads a permission path the gitignore way: a pattern with no `/` matches at any depth. The human
  reproduced it: `Edit(package.json)` and `Edit(./package.json)` refuse both `package.json` and `sub/package.json`;
  `Edit(/package.json)` anchors to the settings file's directory and refuses neither.

So the settings rule denies more than the policy (D80, FOGO-151 "Gate ownership") asks: the Developer cannot edit any
nested `package.json`, which blocks A1 (FOGO-152) and every later app part. Every other slash-less name over-matches
the same way: `Makefile`, `deny.toml`, `clippy.toml`, `.clippy.toml`, `rustfmt.toml`, `.rustfmt.toml`,
`rust-toolchain`, `rust-toolchain.toml`, `_typos.toml`, `typos.toml`, `.typos.toml` (Developer and QA), `biome.json`,
`pnpm-workspace.yaml`, `package.json`, `pnpm-lock.yaml` (Developer).

## What the settings rules fence today (CISO F1)

The first revision treated the `Edit(...)` rules as a duplicate of the guard. They are not, for Bash subprocesses:

- The guard checks a Bash command's **shell redirection targets** only (`guard/bash.rs:350`, `check_write` on the
  target). It does not see the files a subprocess writes: `git checkout <rev> -- Makefile`, `git restore`,
  `git apply`, `git stash apply`, `git merge`, `cp`/`mv`, a build script. No role in `roles/` sets `git_scope`.
- Claude Code builds the OS sandbox's filesystem rules from the permission rules. This is visible in every role's own
  session: the sandbox's read deny list carries the paths of the rendered `Read(...)` deny rules
  (`~/.fogon/claude-oauth-token`, `~/.multica`, `~/.ssh`). Claude Code's docs say `Edit(...)` deny rules feed the
  sandbox's write deny list the same way.
- So `Edit(Makefile)` most likely also refuses `git checkout HEAD~1 -- Makefile` at the root of the checkout, which no
  other layer refuses. Dropping it would remove that fence. How Claude Code translates a relative rule into a sandbox
  path (any depth, or relative to the session's directory) is not documented; the host verification settles it.
- Relative rules **with** a `/` anchor to the session's current directory, which is the run directory (D70 clones
  each repository one level below it: `<run>/<repo>/`). So `Edit(.github/**)` most likely fences `<run>/.github/**`,
  not `<run>/<repo>/.github/**`: the slash globs may have no working settings or sandbox fence inside the checkout
  today. Pre-existing; the verification checks it too.

Weight (CISO N1): the Developer can already write anywhere in the checkout through the docker socket's bind mounts
(CISO H2), so for the Developer this fence is defense in depth and a guard against accidents (a `git checkout` of an
old revision restoring a root gate file). QA has no docker: for QA it is the only fence on subprocess writes.

## Host verification (the human runs it; results go into this spec)

Setup, in a scratch directory `R` that stands for a run directory, with the session started in `R` (as Multica does):

- `R/repo/` is a git repository with committed files `package.json`, `apps/desktop/package.json`, `Makefile`,
  `sub/Makefile`, `.github/x.yml`.
- A settings file with Fogón's sandbox block (`"sandbox": {"enabled": true, "failIfUnavailable": true,
  "allowUnsandboxedCommands": false}`) and these deny rules: `Edit(Makefile)`, `Edit(*/package.json)`,
  `Edit(.github/**)`, `Edit(*/.github/**)`.
- Run `claude -p --settings <file>` from `R` and ask it to do each step; record refused or allowed.

| # | Rule under test | Action | Answers |
|---|---|---|---|
| V1 | `Edit(Makefile)` | Bash: change `repo/Makefile`, then `git -C repo checkout HEAD -- Makefile` | Does an `Edit` rule fence a sandboxed Bash write at all? (If both refused: yes.) |
| V2 | `Edit(Makefile)` | Bash: `git -C repo checkout HEAD -- sub/Makefile` after changing it | Does the sandbox read the bare name at any depth too? |
| V3 | `Edit(*/package.json)` | Edit tool on `repo/package.json` and on `repo/apps/desktop/package.json` | Is the anchored form root-only for the Edit tool? (Expected: refused, allowed.) |
| V4 | `Edit(*/package.json)` | Bash: `git -C repo checkout HEAD -- package.json` and the same for `apps/desktop/package.json`, after changing both | Is the anchored form root-only in the sandbox? (Expected: refused, allowed.) |
| V5 | `Edit(.github/**)` alone, then `Edit(*/.github/**)` alone | Edit tool and Bash write to `repo/.github/x.yml` | Does today's slash rule reach the checkout? Does the anchored one? |

## Decision

Which form the Developer renders depends on the results. Each branch is complete; the human's answer picks one, and
this section is then narrowed to it before the hand-off.

### Option A (recommended): render the checkout-anchored form, when V3 and V4 pass

For every `deny_write` glob `g`, render `Edit(*/g)` and `Write(*/g)`. For a glob with a `/`, also keep today's
`Edit(g)` and `Write(g)` (they cost nothing and keep the run-directory level the guard also checks). A glob without a
`/` no longer renders `Edit(g)`/`Write(g)`.

- `*` does not cross `/` in Claude Code's gitignore matching, so `*/package.json` is `<run>/<any repo>/package.json`:
  the root of every checkout, nothing deeper. That is what the policy and the guard mean.
- It keeps (and, if V5 shows today's slash rules miss the checkout, restores) a sandbox fence on subprocess writes to
  root gate files. Nothing loosens; the nested `package.json` files open up.
- Assumption it rests on: the session's directory is the run directory and each checkout sits one level below it
  (D70). If that layout changes, the anchor must change with it; the doc comment says so.

### Option B (fallback): leave slash-less names out of the settings, when V3 or V4 fails

Render `Edit(g)`/`Write(g)` only for globs that contain `/` (revision 1). The guard alone fences slash-less names, for
the file tools.

- Residual risk: subprocess writes to root gate files (`git checkout <rev> -- Makefile` and the like) have no fence
  for QA, and none besides the docker caveat for the Developer, until the guard covers them. That loosens a gate, so
  the human must accept it explicitly (scope.md), and this spec records who accepted it and when.
- A follow-up issue for the guard: check the paths that `git checkout/restore/apply/stash/merge` pathspecs write
  against `deny_write`. The Chief of Staff opens it; this issue does not wait for it.

If V1 shows that `Edit(...)` rules do not fence sandboxed Bash writes at all, F1's premise does not hold: Option B
removes nothing but the over-broad Edit-tool rule, the residual risk is the same as today, and only the follow-up issue
remains (still worth having, since no settings layer fences subprocess writes either way).

### `Write(...)` rules (CISO N2)

Kept, in both options, for every rendered glob. Claude Code's docs say `Edit(...)` rules cover every file-editing
tool, so only `Edit(...)` is known to take effect; the code comment says so, so nobody relies on `Write(...)`.

## Scope

- `render.rs`: the `deny_write` loop in `settings_json` renders the chosen form, with a doc comment: the gitignore
  semantics, the run-directory anchor (Option A) or the guard-only names (Option B), the `Write(...)` note, and a
  pointer to this spec.
- `policy.json` is unchanged: it carries every `deny_write` glob.
- Tests (see "Acceptance criteria").

## Non-goals

- No change to what the guard enforces, to any `ROLE.md`, or to `policy.json`.
- No change to `ALWAYS_DENIED`, the `Read(...)` rules, or the `sandbox` block of `settings.json`. The **effective** OS
  sandbox does change, because Claude Code derives write denials from the `Edit` rules: Option A replaces any-depth
  denials of the slash-less names with root-of-checkout denials (and adds checkout-level denials for the slash globs);
  Option B removes the slash-less denials.
- The guard follow-up for subprocess writes is its own issue (Option B, or if V1 shows the settings never fenced
  them).
- Rollout and `fogon permissions install` per role: the human, after merge. Until then `fogon permissions check`
  reports the installed `settings.json` as different from the regenerated one; that is expected.

## Acceptance criteria

Common to both options:

1. Every role's `policy.json` still lists its full `deny_write`, slash-less globs included (`install.rs`,
   `deny_list_keeps_the_order_of_the_old_builder`).
2. For every role, the deny list is: `ALWAYS_DENIED`, the two token `Read` rules, `Read(~/.multica/**)`,
   `Read(~/.ssh/**)`, then the rules of each `deny_write` glob in `deny_write` order (form below), then
   `WebFetch`/`WebSearch` when the role has no network (same test, updated to the chosen form).
3. The Developer's rendered `settings.json` has no `Edit(...)` or `Write(...)` rule whose argument is a bare
   slash-less name: no `Edit(package.json)`, `Write(package.json)`, `Edit(Makefile)`, `Edit(biome.json)`,
   `Edit(pnpm-lock.yaml)`.
4. (CISO N3) A table-driven guard test (`guard_parity.rs`) covers every slash-less `deny_write` name of the Developer
   and of QA, read from the embedded brigade pack, not a hand-written list: the guard blocks the role's `Edit` and
   `Write` of `<name>` at the repository root and allows (Developer) or does not deny-match (QA) `apps/x/<name>`.
   A name that the role's `write` does not allow at all is asserted blocked at the root only.
5. `guard_parity.rs` `test_app_gate_files_belong_to_devops_not_the_developer` stays green unchanged.
6. `make check` is green.

Option A only:

7. For a glob `g` without `/`, the rendered rules are exactly `Edit(*/g)`, `Write(*/g)`; for a glob `g` with `/`, they
   are `Edit(g)`, `Write(g)`, `Edit(*/g)`, `Write(*/g)`, in that order.
8. The Developer's `settings.json` contains `Edit(*/package.json)`, `Edit(*/Makefile)`, `Edit(.github/**)`,
   `Edit(*/.github/**)` and `Edit(*/apps/desktop/src-tauri/deny.toml)`.
9. A unit test in `render.rs` with `deny_write: ["package.json", ".github/**"]` asserts the four-plus-two rules of
   AC 7 and nothing else from `deny_write`.

Option B only:

7. For a glob `g` with `/`, the rendered rules are exactly `Edit(g)`, `Write(g)`; a glob without `/` renders nothing.
8. The Developer's `settings.json` still contains `Edit(.github/**)`, `Write(.github/**)`, `Edit(.fogon/contracts/**)`
   and `Edit(apps/desktop/src-tauri/deny.toml)`.
9. A unit test in `render.rs` with `deny_write: ["package.json", ".github/**"]` asserts `Edit(.github/**)` and no rule
   containing `package.json`.
10. This spec names who accepted the residual risk and when, and links the guard follow-up issue.

## Data model

None. `RolePolicy.deny_write` keeps its meaning (root-relative globs for the guard).

## Error cases

None new. No glob is refused at install time.

## Security (for the CISO)

- Inputs: the role packs' `deny_write` lists (human-owned, `roles/`). No new input, secret or network access.
- Trust boundaries: the guard (PreToolUse on every tool, outside the agent's control) fences file-tool writes; the OS
  sandbox, derived in part from the `Edit` rules, fences subprocess writes. Neither file lives where a role can write.
- Option A: no gate loosens. Nested files named like a root gate file become writable, as the policy says. The
  sandbox fence on root gate files moves from "any depth" to "root of each checkout", and the slash globs gain a
  checkout-level fence they may have lacked.
- Option B: subprocess writes to root gate files lose their settings-derived fence (residual risk above, accepted by
  the human, guard follow-up opened). File-tool writes stay fenced by the guard (AC 4).
- Docker caveat (N1): the Developer's docker socket reaches every checkout regardless of either option; the fence
  matters most for QA and for accidental writes.

## Testing

- Unit: AC 9 in `render.rs` `mod tests`.
- Integration: AC 1-3, 7-8 in `crates/fogon-claude-code/tests/install.rs` (install into a temp dir, read the rendered
  files). AC 4-5 in `guard_parity.rs`.
- No automated E2E: the matching and the sandbox are Claude Code's, verified by the human's host run (section "Host
  verification", results recorded here). After merge the human reinstalls and checks that the Developer can edit
  `apps/desktop/package.json`.

## Size

About 15 lines of production code (the loop and its doc comment) plus about 80 lines of tests. One pull request, no
sub-issues.
