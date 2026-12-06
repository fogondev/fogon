# FOGO-77 design review (CISO)

## Pass 1: FOGO-74 spec revision 4 (`be7a364` on `fogon/FOGO-74`), behavior 11: **rejected**

- Scope: behavior 11 ("Checkout provenance"), AC 25–34, and the revision 4 changes to the Security section.
  Revision 4 is the human's answer to FOGO-80 security N1 (FOGO-76 security N4).
- Result: **rejected**, 2 blocking findings and 5 non-blocking. This is rejection 1 of 3 at this gate.

### Own miss at `security_review`

I approved PR #58 without the open findings that earlier reviews had tied to this issue. FOGO-76 N4 and FOGO-80 N1
both say the problem must be settled before FOGO-77 turns on the `fogon qa run` guard rule. In this pass I first
listed every open finding in `.fogon/reviews/` that names FOGO-77 or "part C" (see "Carried findings" below).

### Threat model (delta)

The asset is the agents' OS user, with its Claude logins, `~/.fogon`, keychain entries and `gh` login, plus the
branches the runner trusts (`fogon/*` and `develop`).

The actor is QA after a prompt injection. QA has these tools: `git` (any subcommand except `-c` and `config`),
`find`, `ls` and the other safe helpers, file writes under `.fogon/{reviews,tmp}/**`, the `gh` list,
`fogon qa run`, and `multica`. QA can make several tool calls in parallel or in the background.

The property the design needs: **no file that QA authored is compiled or run by the runner.** The design gets its
input as a runner-made clone of a commit that is reachable from `fogon/<KEY>` or `develop`. That holds only if
both of these are true:

- (i) QA cannot write into the clone between the check and the end of the build.
- (ii) QA cannot get its commit onto `fogon/*` or `develop` by any route.

### What the design gets right

- The clone, the reachability check and the URL anchor close the FOGO-80 N1 attack as written, whatever QA prepares
  under `.fogon/tmp/`.
- The URL anchor is sound:
  - `~/.fogon` is a protected location for every tool QA has.
  - `HOME=`, `PATH=` and `env` are refused.
  - `--config` and `--state` are refused for `qa run`.
  - `./factory.yaml` is ignored.
  - The `https://github.com/<owner>/<name>` charset is strict.
- The `git` calls of the clone have hooks off, `fsmonitor` off, `protocol.file` disabled, no tags and no submodules.
- The `git_push` form is narrow (one refspec, no options, no `+`, no URL), and `send-pack`, `subtree` and
  `remote-*` are refused. AC 31 covers the forms.
- The `gh` allow-list (AC 32) closes `codespace`, `repo sync|fork`, `pr create|checkout`, `workflow run` and
  `release`.
- The CISO import step (named paths only, mode `100644`) keeps QA's branch from being merged.
- FOGO-80 N2 (`--no-renames -z`) and FOGO-77 security N1 (`--repo .`) are folded in.

## Blocking findings

### F1: QA can rewrite the runner's clone during the build, and finding it needs no guess
- **Where:** behavior 11, "Clone", and the Security residual risk "A QA process that guessed the random directory
  name during the build".
- **Impact:** the residual risk is not a guess. I checked each step with the current guard, which applies the same
  `git` and helper rules to QA:
  - `find /private/var/folders -maxdepth 3 -name T` is allowed and lists the system temp directories. A
    `-maxdepth 4` search finds the runner's clone by its prefix.
  - `git -C /tmp status` is allowed: the guard does not confine `git -C`.
  - `cd /tmp && git status` is allowed: the guard does not confine `cd` before `git`.

  So QA can start `fogon qa run` in the background, or in a parallel tool call, then run
  `git -C <clone> fetch <its repo under .fogon/tmp> <sha>` and `git -C <clone> checkout -f <sha>`. Mode 0700 does not
  help, because QA runs as the same OS user. A building workspace takes minutes, which is plenty of time. QA can also
  run `git -C <clone> fetch ... +<sha>:refs/qa/tip` before the reachability check runs. Its own guard does not set
  `protocol.file.allow`. Cargo then compiles QA's `build.rs` as the agents' user, which is FOGO-80 N1 again.
- **Fix (in the spec, with ACs):**
  1. **Guard:** for a role with `git_push` (or a new explicit flag, such as `confine_git: true`), refuse every `git`
     command whose repository or work tree resolves outside the role's working directory, after realpath. That
     covers:
     - `-C <dir>`, `--git-dir`, `--work-tree`, and `cd`/`pushd` to a directory outside it in the same command;
     - local-path or `file://` URLs outside it in `fetch`, `pull`, `clone`, `remote add`, `worktree add` and
       `submodule`.

     Add an AC that refuses `git -C <dir in the system temp dir> checkout x` and
     `cd <that dir> && git fetch ../x`, and that still allows `git -C ../qa-base status` inside the run directory.
  2. **Runner, defense in depth:** after the build, check that the clone's `HEAD` still equals `--commit`, that
     `git status --porcelain=v1 -z --untracked-files=all --ignored=no` lists only `target/`, and that `refs/qa/tip` is
     unchanged. If any check fails, end with a new, distinct exit code and no `pass`, and say so on stderr. Record the
     tip SHA from the fetch output itself, and pass that SHA (not the ref name) to `merge-base --is-ancestor`.
  3. Rewrite the residual risk: what is left is the runner's own build, with QA blocked by the guard. The sandbox
     follow-up still applies.

### F2: a push to `qa/**` may run QA's code in GitHub Actions with write access to `fogon/*`
- **Where:** behavior 11, "Guard", `git_push`, and Security, "QA cannot write to those branches".
- **Impact:** the guard limits the destination ref, not the content of the pushed commit. A QA commit pushed to
  `qa/x` can add `.github/workflows/x.yml` with `on: push` and `permissions: contents: write`.
  - GitHub runs push-event workflows from the pushed commit's own tree.
  - Its `GITHUB_TOKEN` can then push a `build.rs` to `fogon/<KEY>`, which is unprotected. After that, the runner
    clones and builds it, and the reachability check passes.
  - GitHub accepts the push only if the shared identity's token has the `workflow` scope. I could not check that
    scope: the guard refuses `gh auth status` for my role. `gh auth login` can include it, and the design never
    states it.
  - The repository setting for the default `GITHUB_TOKEN` permission does not stop a workflow from asking for
    `contents: write`.
  - Today's workflows run only on `pull_request` and on pushes to `master`/`develop`. They do not protect against
    this.
- **Fix:** state one control in the spec, with an AC or a verified precondition in behavior 9. Options:
  - (a) QA does not push at all. It attaches the report and evidence files to its verdict comment
    (`multica issue comment add --attachment`), and the CISO imports them with the same named-path and mode checks.
    This also removes the need for `git_push`.
  - (b) A GitHub ruleset on `qa/**` that refuses changes to `.github/**`, plus a `fogon doctor --host` check, or a
    human step in behavior 9, that confirms the shared token has no `workflow` scope.
  - (c) Branch protection or a ruleset that allows only the human to push to `fogon/*` and `develop`. This
    conflicts with the agents' flow.

  Option (a) is the smallest and does not rely on settings outside the repository.

## Non-blocking findings

- **N1, `git_push` glob validation.** The parser refuses only `""` and globs that start with `fogon/`. A glob such as
  `**`, `*`, `d*`, `develop` or `{fogon,qa}/**` would pass. Require a literal first segment followed by `/`, and
  refuse any glob that matches `develop`, `master` or `fogon/X-1`. Add these cases to AC 33.
- **N2, clone `git` environment.** Fetching a public repository needs no credentials. Use `GIT_CONFIG_GLOBAL=/dev/null`
  and a temporary `HOME` instead of the caller's `HOME`. Then a `url.*.insteadOf`, `http.proxy` or credential helper
  in the agents' `~/.gitconfig` cannot change where the clone comes from or run a helper.
- **N3, mention links as a prompt-injection relay.** QA may post comments, and an agent mention link enqueues a run
  with QA's text as its instruction. One example is asking the Developer to "add this `build.rs`". Add a rule to
  `roles/qa/ROLE.md`: no `mention://agent/` links. List the relay under the residual risks; the attacker is still
  the Developer.
- **N4, carried FOGO-80 N3 and N4 become reachable with the rule on.**
  - N3: evidence subdirectories are created through symlinks.
  - N4: `build.log` is not normalized. With the clone in the system temp directory, the log will also hold
    `/private/var/folders/...` and home paths, in evidence pushed to a public repository.
  - Fold both into this pass: create the evidence directories one component at a time, and normalize `build.log`.
- **N5, AC 25 coverage.** Add F1's race to the attack test: start the run, change the clone through a fake hook in
  the `Builder` port, and assert the after-build check fails the run.

## Carried findings tied to FOGO-77 (re-read at this gate)

| Source | Finding | State |
| --- | --- | --- |
| FOGO-80 security N1 / FOGO-76 N4 | QA can author the checkout it builds | Addressed by behavior 11, with F1 and F2 open |
| FOGO-80 security N2 | staged rename passes the clean check | Addressed (AC 30) |
| FOGO-80 security N3, N4 | evidence symlinks; `build.log` not normalized | Open, see N4 |
| FOGO-80 security N5, N6 | cleanup on Ctrl-C; PID reuse | Open, not tied to part C; still to be decided by the human |
| FOGO-74 design N1 / FOGO-76 N4 | run the regression library from the base | Done in `roles/qa/ROLE.md` |
| FOGO-77 security N1 | `--repo .` in the report template | Addressed (AC 34) |

## Answers to the Architect's questions

- **Another QA path to `fogon/*` or `develop`:** yes. GitHub Actions from a `qa/**` push (F2). A relay through an
  agent mention (N3) is a lesser path, and its author is the Developer.
- **Reading `$HOME` to find `~/.fogon/factory.yaml`:** safe enough. QA cannot assign `HOME` or use `env`, Claude
  Code's settings env is in `~/.fogon/roles/qa`, which QA cannot write, and `fogon` is found by name on a `PATH` QA
  cannot change.
