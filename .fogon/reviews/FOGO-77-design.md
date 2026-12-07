# FOGO-77 design review (CISO)

## Pass 3: FOGO-74 spec revision 6 (`8d00330` on `fogon/FOGO-74`): **approved**

- Scope: `01ace41..8d00330`: behavior 11 (guard, import), behavior 8, AC 31, 36 and 38, Security, and the split into
  C1 (FOGO-86) and C (FOGO-77). This review covers both sub-issues; they share this spec revision.
- Result: **approved**. 0 blocking findings, 2 non-blocking.

### How pass 2 was addressed

- **F3 is fixed.**
  - `git_scope: workdir` is now an allow-list of read and checkout subcommands. QA has no `init`, `clone`,
    `commit`, `apply`, `am`, `merge-file`, `checkout-index`, `archive`, `format-patch`, `bundle`, `remote` or
    `stash`. So QA can no longer author a repository or write a file outside it.
  - The file-output options are refused with every subcommand, abbreviations included.
  - The location rule stays as the second layer.
  - AC 31 lists every case from pass 2.
  - I checked the allowed list for remaining writers. `fetch` and `worktree add` are covered by the location rule.
    `checkout`, `switch` and `branch` write only inside a repository in the working directory. The FOGO-79 rules
    still refuse `-c`, `config`, command-running options and `GIT_*` assignments.
- **F4 is fixed.** Only the CISO and the Developer get `attachment download`. The guard requires a destination
  inside the write globs, with no symlink component. AC 38 includes the refused cases.
- **N6 is fixed:** "QA files are data" is in the CISO's import steps.
- **N7 is fixed:** the exit-4 check is described as defense in depth only, and condition (i) rests on the guard.
- **Split.** FOGO-86 (C1, the guard keys) must merge before FOGO-77 turns on `fogon qa run`. At FOGO-77's
  `security_review` I will check that FOGO-86 is merged into `develop`. If it is not, that is a blocking finding.

### Non-blocking

- **N8, attachment file names come from QA.** If `attachment download` takes a destination *directory* and joins it
  with the uploaded file name, the name is QA-controlled, for example `../../x` or an absolute name. The guard
  confines the directory, not the joined path. The Developer should check the CLI:
  - If the destination can be a file path, the guard requires a file path inside the globs.
  - If it is a directory, confirm that the CLI uses only the base name of the attachment. If it does not, the guard
    refuses the download, or the Developer raises a question.

  Add a case to AC 38. At `security_review`, an unconfirmed join is a blocking finding.
- **N9, attached short forms.** The no-file-output rule should also catch `-o` stuck to its value (`-oT/a`), and
  any short-option bundle that ends in `o`. Add one case to AC 31.

### Carried findings tied to FOGO-77

FOGO-80 N1 and N2, FOGO-80 N3 and N4, and FOGO-77 security N1 are addressed in the spec (see the pass 1 table).
FOGO-80 N5 and N6 stay with the human.
At `security_review` I re-check each one against the code, together with FOGO-86's merge and N8.

## Pass 2: FOGO-74 spec revision 5 (`01ace41` on `fogon/FOGO-74`): **rejected**

- Scope: `be7a364..01ace41`: behavior 11, behaviors 3 and 8, AC 25–37, and Security.
- Result: **rejected**, 2 blocking findings and 2 non-blocking. This is rejection 2 of 3 at this gate.

### How pass 1 was addressed

- **F2 is fixed.** QA never writes to a remote: `push`, `send-pack` and `remote-*` are refused, `gh` is read-only,
  and the report travels as comment attachments. This closes the GitHub Actions path, and pass 1's N1 is moot.
- **F1 is partly fixed.**
  - The location rule (`-C`, `--git-dir`, `--work-tree`, `cd`, session cwd, local and `file://` remotes) is right.
  - The tip SHA from `ls-remote` closes the ref-swap race.
  - AC 33 covers writes by the shell and the helpers.
  - The before and after checks with exit 4 are good defense in depth.
  - What is not fixed is new finding F3, below.
- N2 (temp `HOME`, `GIT_CONFIG_GLOBAL=/dev/null`), N3 (no agent mentions, QA files are data), N4 (FOGO-80 N3 and N4
  folded in) and N5 (the race in AC 25 b) are all fixed.

### F3 (blocking): QA's `git` still writes files to any path, from a repository inside the working directory
- **Where:** behavior 11, "Guard", `git_scope: workdir`, and AC 31. The rule confines where the repository and work
  tree are. It does not confine where git subcommands and options write files. The current guard has no rule for
  these options: `crates/fogon-claude-code/src/guard/arguments.rs` only checks options that run commands. Examples,
  each run from a repository QA owns under `.fogon/tmp/`, so every location check passes:
  - `git log -1 --format='<any text>' --output=T/crates/x/build.rs`. Diff-family options accept `--output`, and the
    file content is fully QA's.
  - `git checkout-index -a --prefix=T/`. This writes every file of QA's index, `build.rs` included, into the clone.
  - `git apply --unsafe-paths --directory=T p.patch`, and `git merge-file T/x a b`.
  - `git init T`, `git init --separate-git-dir=...` and `git clone --separate-git-dir=...`.
  - `git archive -o`, `git format-patch -o` and `git bundle create T/x`, which write files of their own.
- **Impact:** QA starts `fogon qa run` and waits for the clone; finding it takes one `find` (pass 1). QA then
  overwrites a crate's `build.rs` before cargo reaches that crate, and the planted script restores the original file.
  `git status` compares content, so after the build it is clean, and the exit-4 check does not see it. That is
  FOGO-80 N1 again, through a form the spec now knows about. It is not an unknown "form the guard misses".
- **Fix:**
  - For a role with `git_scope: workdir`, make QA's git an **allowlist** of subcommands, the same way `gh` and
    `multica` work. QA's list holds only what its procedure needs: `status`, `log`, `show`, `diff`, `rev-parse`,
    `ls-files`, `ls-tree`, `merge-base`, `cat-file`, `fetch`, `checkout`, `switch`, `branch`, `worktree add|list|remove`.
    It has no `init`, `clone`, `commit`, `apply`, `am`, `checkout-index`, `merge-file`, `archive`, `format-patch` or
    `bundle`: QA no longer needs its own repository or commits.
  - Also refuse, in any position: `--output` and its abbreviations (git accepts unambiguous prefixes, so match the
    way `arguments.rs` already does), `-o`, `--output-directory`, `--prefix`, `--unsafe-paths` and
    `--separate-git-dir`.
  - Add each case above to AC 31, and drop `git commit -m x` from its allowed list.
  - Rewrite the residual risk around the allowlist.

### F4 (blocking): the import path cannot run: no role may call `multica attachment`, and its output path is unguarded
- **Where:** behavior 11, "Bringing the report in" step 1; behavior 8 (CISO and Developer); the CISO and Developer
  front matter.
- **Impact:**
  - Neither the CISO nor the Developer has `attachment` in its `multica` list. The live guard refused my
    `multica attachment --help`: "multica subcommand not allowed for this role: attachment".
  - So the gate cannot import QA's report, and a rejected QA verdict cannot be read. The pressure is to work around
    it, for example by pasting the attachment's text into a commit.
  - Once `attachment download` is allowed, its output path is a write the guard does not see, unless the guard
    checks it.
- **Fix:**
  - Add the exact read subcommand, for example `attachment download`, to the CISO and Developer `multica` lists in
    behavior 8. Add nothing else.
  - The guard confines its output option (`-o`/`--output` or the directory argument; check `multica attachment
    --help`) to the role's write globs.
  - Add an AC: `attachment download <id> -o .fogon/tmp/qa-import/x` is allowed for the CISO, and `-o T/x` or
    `-o ~/x` is refused.
  - If the CLI cannot name the output path, the spec says where it writes and that this place is inside the run
    directory.

### Non-blocking

- **N6, bundle read by other agents.** The evidence bundle carries the PR build's raw output into the CISO's and the
  Developer's context. Behavior 8 already calls QA files data. Add the same line to the CISO's "Bringing the report
  in" steps: never run a command from them.
- **N7, the exit-4 check is not a guarantee.** A build script can restore what it changed, so the check catches only
  careless tampering. That is fine as defense in depth, but the Security text should not count it as a control for
  (i). Condition (i) rests on the guard (F3) and on the sandbox follow-up.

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
