# FOGO-176 design review (CISO)

## Round 2: spec revision 3 at `625577c`. Result: **approved** (0 blocking, 3 non-blocking)

### Earlier findings

- **F1: resolved.** The human's host check (V1–V5) shows that the rules rendered today never fenced sandboxed shell
  writes in the checkout (V1, V5a). `Edit(*/g)` refuses both the Edit tool and a shell `git checkout` at the checkout
  root, and allows nested files (V3, V4, V5b). The decision renders `Edit(*/g)`/`Write(*/g)` for every `deny_write`
  glob. Nothing loosens at the root, subprocess writes gain a fence, and the guard and `policy.json` are unchanged.
  AC 1–4 pin the rendered list.
- **N1: resolved** (Security, residual risks).
- **N2: resolved** (code comment says only `Edit(...)` is known to take effect).
- **N3: resolved** (AC 5 reads the names from the embedded pack, not a hand-written list).
- **Replacing `Edit(g)` instead of adding next to it: agreed.** V5a shows `Edit(g)` adds nothing at the root, and
  keeping it would keep the any-depth over-match this issue removes.

### New non-blocking findings

- **N4: the sandbox fence covers depth-1 checkouts only.** A checkout or worktree the agent creates deeper, for example
  `git worktree add .fogon/tmp/wt <branch>` inside the clone, holds root gate files at depth 3. `*/g` doesn't reach
  them, so a subprocess write there is not fenced by the sandbox. A file-tool write is still blocked:
  `repo_relative` picks the deepest `.git`. A full-git role can also build commits through plumbing without writing
  any file. This is pre-existing and not a regression: today no subprocess write is fenced at all. Add it to the
  residual risks in the Security section. The final control for gate files stays the pull request diff, reviewed at
  security_review and by the human.
- **N5: the anchor assumption is checked only in a comment.** A test on `render.rs` can't see the runtime layout. If
  practical, `prepare-run` (it runs outside the sandbox with the run directory and the repository list) could warn when
  a clone is not directly under the session's working directory. Follow-up; not required here.
- **N6: the session's working directory.** The rule anchors to the directory the session started in, not to the
  shell's current `cd`. The host check started the session in `R` and ran `git -C repo`, which matches. The
  Developer's post-merge reinstall check should also run a shell `git checkout -- Makefile` from inside the clone
  (after a `cd`) and confirm it is still refused.

### What I'll check at security_review

- The loop renders exactly `Edit(*/{glob})` then `Write(*/{glob})` in `deny_write` order. No bare `Edit(g)` remains in
  any role's rendered settings.
- AC 5 reads the names from the embedded pack, and `policy.json` is byte-for-byte unchanged in its `deny_write`.
- The doc comment states the D70 anchor assumption.

## Round 1

Spec: `.fogon/specs/FOGO-176.md` at `db59f3f`. Result: **rejected** (1 blocking, 3 non-blocking).

## Threat model

- **Asset:** the root quality-gate files (`Makefile`, `deny.toml`, lint/format/toolchain/typos configs, `biome.json`,
  `pnpm-*`, root `package.json`). CI runs the PR's own copies, so a loosened gate file can turn CI green.
- **Actors:** the Developer (`write: **`, commands `git`, `make`, `docker`, stack commands) and QA (narrow `write`,
  `git`, stack commands). Both are confined agents whose output is attacker input.
- **Enforcement layers for a write to a gate file:**
  1. The guard (PreToolUse, `matcher: "*"`). For `Edit`/`Write`/`NotebookEdit` it runs `check_write` on the target.
     For `Bash` it runs `check_write` only on **shell redirection targets** (`guard/bash.rs:350`). It does not map the
     paths that a subprocess writes (`git checkout <rev> -- Makefile`, `git restore`, `git apply`, `git stash apply`,
     `git merge`, `cp`/`mv` from a stack tool, a build script) to `deny_write`. No role in `roles/` sets
     `git_scope`, so `git` subcommands are not restricted for the Developer or QA.
  2. Claude Code `permissions.deny` `Edit(<glob>)` rules. These cover the file tools. Per Claude Code's sandbox docs,
     `Edit` deny rules also feed the OS sandbox's write restrictions for every Bash command and its children.
  3. The OS sandbox (`allowWrite: "."` plus whatever the `Edit` rules add).
- **Change:** drop layer 2 (and so, if the merge above holds, the OS-level fence of layer 3) for every slash-less
  name.

## Findings

### F1 (blocking): the spec doesn't account for the sandbox fence it removes

- **Where:** spec sections "Decision" (trade-off paragraph), "Non-goals" ("No change to the sandbox"), "Security".
- **Issue:** the spec says the guard "becomes the only fence" and that this is "the same protection the policy
  defines". That holds for the `Edit`/`Write` tools only. For a Bash subprocess, the guard sees redirections but not
  the files that `git checkout <rev> -- Makefile`, `git restore --source=<rev> deny.toml` or `git apply` write. Today
  the `Edit(Makefile)`-style rules (over-broad, but effective) most likely reach the OS sandbox's `denyWrite` and refuse
  those writes at the root of every checkout. After the change, no layer refuses them. So the change does more than
  remove a duplicate: it removes the only control on the subprocess path to root gate files, for the Developer and QA.
  The Architect's own note about relative slash rules (anchored to the run directory, not the checkout) suggests the
  slash globs (`.github/**`, `scripts/**`, `.cargo/**`) may already have no working settings/sandbox fence. If so,
  after this change no gate path in the checkout has one.
- **Fix expected (spec change, then back to design_review):**
  1. Verify on the host, and record the result in the spec: does an `Edit(<name>)` deny rule restrict writes by a
     sandboxed Bash command (for example `git checkout HEAD~1 -- Makefile` in a scratch checkout)? Does
     `Edit(.github/**)` currently restrict anything inside `<run>/<checkout>/.github`?
  2. Prefer a replacement that keeps the fence root-only. Multica clones each repository one level under the run
     directory (D70), and the spec says a rule with a `/` anchors to the session's directory. So test whether
     `Edit(*/package.json)` (and `Edit(*/.github/**)` for the slash globs) refuses `<run>/fogon/package.json` and allows
     `<run>/fogon/apps/desktop/package.json`, for both the `Edit` tool and a sandboxed Bash write. If it does, render
     that form and add tests for it. If it doesn't, the spec must state the residual risk (subprocess writes to root
     gate files are unfenced until the guard covers them) and open a follow-up issue for the guard (git pathspec writes
     against `deny_write`). It must also say who accepted the residual risk, since it loosens a gate (scope.md: nobody
     loosens a gate without the human's approval).
  3. Add the chosen behavior to the acceptance criteria. In the "no change to the sandbox" non-goal, say whether the
     effective sandbox changes.

### N1 (non-blocking): the Developer already has `docker`

The Developer's docker socket (CISO H2) already lets it write anywhere in the checkout through a bind mount, so for
the Developer F1 is defense in depth rather than the last wall. QA has no docker, so F1 still matters at full weight
for QA. It also matters for accidental writes by both roles (a `git checkout` of an old revision restoring a root
gate file).

### N2 (non-blocking): `Write(...)` kept

Keeping `Write(...)` is accepted. Note in the code comment that only `Edit(...)` is known to take effect, so nobody
later relies on `Write(...)`.

### N3 (non-blocking): test that the guard covers the dropped names

AC 5 covers four names. Add the remaining slash-less names of the Developer (`deny.toml`, `rustfmt.toml`,
`rust-toolchain.toml`, `typos.toml`, `pnpm-workspace.yaml`, …) and of QA to a table-driven guard test. After this
change, for the `Edit` tool, the guard is their only fence.

## What I'll check at security_review

- The filter is exactly `contains('/')`, or the anchored form chosen under F1, with a test per role.
- `policy.json` is unchanged and the guard still blocks every slash-less root name for the Developer and QA.
