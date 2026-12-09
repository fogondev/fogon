# FOGO-176: render `deny_write` as checkout-anchored Claude Code rules

Bug fix in `crates/fogon-claude-code`. No ADR (nothing hard to reverse, no new dependency) and no contract (no HTTP
endpoint).

Revision 3. Revision 2 answered the CISO's design review (`.fogon/reviews/FOGO-176-design.md`, F1 and N1-N3) with two
options that depended on a host check. The human ran it on 2026-12-08 (results below) and chose Option A. This
revision keeps only that option.

## Problem

`settings_json` (`crates/fogon-claude-code/src/install/render.rs`, the `for glob in &policy.deny_write` loop) renders
every `deny_write` glob of a role as `Edit(<glob>)` and `Write(<glob>)`. A `deny_write` glob is relative to the root of
the repository. The guard (`guard/paths.rs`, `check_write`) reads it that way: `*` never crosses `/`, so
`package.json` means only `<repo>/package.json` (`guard_parity.rs`,
`test_app_gate_files_belong_to_devops_not_the_developer`). Claude Code reads these rules differently, and the host
check shows two bugs.

1. **Over-match (the reported bug).** A rule without a `/` matches at any depth, the gitignore way.
   `Edit(package.json)` refuses `apps/desktop/package.json` too, which blocks A1 (FOGO-152) and every later app part.
   The same goes for every other slash-less name: `Makefile`, `deny.toml`, `clippy.toml`, `.clippy.toml`,
   `rustfmt.toml`, `.rustfmt.toml`, `rust-toolchain`, `rust-toolchain.toml`, `_typos.toml`, `typos.toml`,
   `.typos.toml` (Developer and QA), plus `biome.json`, `pnpm-workspace.yaml`, `package.json` and `pnpm-lock.yaml`
   (Developer).
2. **No shell fence (CISO F1, pre-existing).** The guard checks a Bash command's shell redirection targets only
   (`guard/bash.rs:350`). It does not see the files a subprocess writes (`git checkout <rev> -- Makefile`,
   `git restore`, `git apply`, `cp`, a build script). Claude Code turns `Edit(...)` deny rules into OS sandbox write
   denials, but the rules rendered today never reach the checkout's files in the sandbox. That holds for both the
   bare names (V1) and the slash globs (V5a). So today no layer stops a subprocess from overwriting a root gate file.

## Host verification (done by the human, 2026-12-08)

Setup: a scratch directory `R` that stands for a run directory, with the session started in `R` and `R/repo` a git
repository. The settings file had Fogón's sandbox block (`enabled`, `failIfUnavailable`,
`allowUnsandboxedCommands: false`) and `allow: [Edit(**), Bash(*)]`. The shell action is
`git -C repo checkout HEAD -- <file>` on a modified file; the Edit action replaces a word. The control was a session
with only `Edit(nothing.txt)` denied: there the shell checkout restores `Makefile` and `.github/x.yml`.

| # | Rule | Action | Result |
|---|---|---|---|
| V1 | `Edit(Makefile)` | shell checkout of `repo/Makefile` | allowed: a bare rule does not fence a sandboxed shell write |
| V2 | `Edit(Makefile)` | shell checkout of `repo/sub/Makefile` | allowed |
| V3 | `Edit(*/package.json)` | Edit tool on `repo/package.json`, then `repo/apps/desktop/package.json` | root refused ("File is in a directory that is denied by your permission settings."), nested allowed |
| V4 | `Edit(*/package.json)` | shell checkout of both | root refused (the sandbox denied git's unlink), nested restored |
| V5a | `Edit(.github/**)` | Edit tool / shell checkout of `repo/.github/x.yml` | Edit tool refused, shell allowed |
| V5b | `Edit(*/.github/**)` | Edit tool / shell checkout of `repo/.github/x.yml` | Edit tool refused, shell refused |

## Decision

For every `deny_write` glob `g`, with or without a `/`, `settings_json` renders exactly `Edit(*/g)` and `Write(*/g)`,
in `deny_write` order. Today's `Edit(g)` and `Write(g)` are no longer rendered.

- `*/` anchors the rule one level below the session's working directory. Multica starts every session in the run
  directory and Fogón clones each project repository directly inside it (D70: `<run>/<repo>/`). So `*/g` means "`g` at
  the root of every checkout of the run", which is what the policy and the guard mean (V3, V4).
- It fixes both bugs. Nested files named like a root gate file open up (V3, V4), and the root gate files and gate
  directories get an OS sandbox fence on subprocess writes that they lack today (V4, V5b). Compared with today, no
  layer loosens: the Edit tool stays refused at the root (V3, V5b), and the guard is unchanged.
- Why not also keep `Edit(g)` for the slash globs: V5a shows it adds nothing at the root (`*/g` already refuses the
  Edit tool there). It would keep the gitignore over-match for any nested match (for example a nested `scripts/` or
  `.cargo/` directory inside a package), the bug class this issue removes. The guard checks the run directory level
  itself, and no checkout lives there.
- **Assumption (recorded in the code comment and pinned by a test):** the session's working directory is the run
  directory and each checkout is one level below it. If a runtime starts sessions somewhere else (inside the checkout,
  or deeper), these rules stop matching the checkout's root. The guard still fences the file tools then, but the
  sandbox fence on subprocess writes is lost. Any change to that layout must change this anchor in the same pull
  request.
- **`Write(...)` rules (CISO N2):** kept, in the same `*/g` form. Claude Code's docs say `Edit(...)` rules cover every
  file-editing tool, and the host check exercised `Edit(...)` only. So only `Edit(...)` is known to take effect, and
  the code comment says so, so nobody relies on `Write(...)`.

## Scope

- `render.rs`: the `deny_write` loop in `settings_json` renders `Edit(*/{glob})` and `Write(*/{glob})`. Its doc comment
  states the gitignore semantics, the run-directory anchor and its assumption (D70), the `Write(...)` note, and points
  to this spec.
- `policy.json` is unchanged: it still carries every `deny_write` glob as written in the role pack.
- Tests (see "Acceptance criteria").

## Non-goals

- No change to what the guard enforces, to any `ROLE.md`, or to `policy.json`.
- No change to `ALWAYS_DENIED`, the `Read(...)` rules, or the `sandbox` block of `settings.json`. The **effective** OS
  sandbox does change, on purpose: Claude Code derives write denials from the `Edit` rules, so every role with a
  `deny_write` (Developer, QA) gains denials on subprocess writes to its gate paths at the root of each checkout.
- No guard change for subprocess writes (git pathspecs and the like). With this change the sandbox fences them at the
  checkout root. A guard-level check would be defense in depth, and it is not needed to close F1.
- Rollout and `fogon permissions install` per role: the human, after merge. Until then `fogon permissions check`
  reports the installed `settings.json` as different from the regenerated one; that is expected.

## Acceptance criteria

1. For every role, the rendered deny list is `ALWAYS_DENIED`, the two token `Read` rules, `Read(~/.multica/**)`,
   `Read(~/.ssh/**)`, then `Edit(*/g)` and `Write(*/g)` for each `deny_write` glob `g` in `deny_write` order, then
   `WebFetch` and `WebSearch` when the role has no network (`tests/install.rs`,
   `deny_list_keeps_the_order_of_the_old_builder`, updated).
2. Every role's `policy.json` still lists its full `deny_write` exactly as in the role pack (same test, existing
   assertion).
3. The Developer's rendered `settings.json` contains `Edit(*/package.json)`, `Edit(*/Makefile)`,
   `Edit(*/.github/**)`, `Edit(*/.fogon/contracts/**)` and `Edit(*/apps/desktop/src-tauri/deny.toml)`. It contains no
   `Edit(...)` or `Write(...)` rule whose argument does not start with `*/`: in particular no `Edit(package.json)`,
   `Edit(Makefile)` or `Edit(.github/**)`.
4. A unit test in `render.rs` `mod tests` with `deny_write: ["package.json", ".github/**"]` asserts that the rules
   rendered from `deny_write` are exactly `Edit(*/package.json)`, `Write(*/package.json)`, `Edit(*/.github/**)`,
   `Write(*/.github/**)`, in that order. Its doc comment names the anchor assumption (D70 layout).
5. (CISO N3) A table-driven guard test in `guard_parity.rs` reads every slash-less `deny_write` name of the Developer
   and of QA from the embedded brigade pack (not a hand-written list). For each name it asserts that the guard blocks
   the role's `Edit` and `Write` of `<name>` at the repository root, and, for the Developer, allows `Edit` of
   `apps/x/<name>`.
6. `guard_parity.rs` `test_app_gate_files_belong_to_devops_not_the_developer` stays green unchanged.
7. `make check` is green.

## Data model

None. `RolePolicy.deny_write` keeps its meaning (globs relative to the repository root).

## Error cases

None new. No glob is refused at install time. A glob that already starts with `*/` would render as `*/*/...`, a rule
two levels deep. No role pack has one, and the pack format documents `deny_write` as root-relative, so no special case
is needed.

## Security (for the CISO)

- **Inputs:** the role packs' `deny_write` lists (human-owned, `roles/`). No new input, secret or network access.
- **Trust boundaries:** the guard (PreToolUse on every tool call, outside the agent's control) fences file-tool writes
  at the root. The OS sandbox, built in part from the `Edit` rules, fences subprocess writes. With this change it does
  so at the root of each checkout for every gate path. Neither the settings nor the policy file lives where a role can
  write.
- **What loosens:** nothing at the checkout root. Nested files named like a root gate file become writable, as the
  policy says (for example `apps/desktop/package.json`).
- **What tightens:** subprocess writes to root gate files and gate directories (`git checkout <rev> -- Makefile`,
  `git restore .github/...`), which no layer refused before (V1, V5a).
- **Residual risks:**
  - The anchor depends on the run layout (see "Assumption").
  - The Developer's docker socket (CISO H2, N1) can still write anywhere in the checkout through a bind mount. That is
    pre-existing and not changed here, so for the Developer the new fence covers accidents and ordinary shell paths,
    and for QA (no docker) it is the fence.

## Testing

- Unit: AC 4 in `render.rs`.
- Integration: AC 1-3 in `crates/fogon-claude-code/tests/install.rs` (install into a temp dir, read the rendered
  files). AC 5-6 in `guard_parity.rs`.
- No automated E2E: the rule matching and the sandbox belong to Claude Code, and the human's host check (above)
  verified them. After merge the human reinstalls and checks that the Developer can edit `apps/desktop/package.json`.

## Size

About 10 lines of production code (the loop and its doc comment) plus about 80 lines of tests. One pull request, no
sub-issues. The carried CISO findings are placed: F1 is the Decision and AC 1-4, N1 is the Security section, N2 is the
code comment (Decision), and N3 is AC 5.
