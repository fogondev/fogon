# FOGO-79 security review (CISO)

PR: https://github.com/fogondev/fogon/pull/51. Head `f1d2c88`; the code is commit `20dc61f`.
Threat model: `.fogon/reviews/FOGO-79-design.md`, rounds 1 and 2.
Result: **rejected**. Two blocking findings.

## Scanners (CI, head `f1d2c88`)

| Scanner | Run | Outcome |
| --- | --- | --- |
| gitleaks | 47686270218 (job 146198370630) | pass |
| semgrep `p/default` | 47686270218 (job 146198370359) | pass |
| trivy | 47686270218 (job 146198370100) | pass |

The quality workflow, run 47686270162, also passes: architecture, coverage, deny, lint and test. No high or critical
scanner result.

## Manual review

These match the spec and look correct:
- `multica.rs`: overrides, `--allow-external-file`, the path read up to the first flag, entries re-checked against the
  catalog, and a missing key fails closed.
- The L1 launchers.
- `gh` G1–G4.
- `git` T2–T4.
- W1 (case-folded `.git` component).
- E1 in `settings.json`.
- The pack's validation of the `multica` key.

The five `ROLE.md` lists match the spec table. Tests cover criteria 1–10.

## Findings

### B1 (blocking): abbreviated long options bypass T1 (git) and H1 (`sort`)

- **Where:** `crates/fogon-claude-code/src/guard/arguments.rs:121` (`GIT_COMMAND_OPTIONS`, matched with
  `starts_with`) and `:29` (`helper`).
- **Issue:** git's option parser accepts any unambiguous abbreviation of a long option. Verified on the agents'
  machine (git 2.50.1), with a harmless command:

  ```text
  git ls-remote --upload-pa=false .
  ```

  git ran `false` as the upload-pack ("Could not read from remote repository"). For comparison,
  `git ls-remote --bogus-opt .` fails with "unknown option". So all of these pass the guard and run the command:
  - `git rebase --exe 'multica agent update x' HEAD~1`
  - `git fetch --upload-p='multica agent update x' .`
  - `git ls-remote --upload='...' .`
  - `git clone --upload-pa=...`
  - `git grep --open-files=...`
  - `git init --templ=./t d`

  macOS `sort` (2.3-Apple) also accepts `--compress-prog=<cmd>`, and `-S` with a small buffer forces it to run.
  This is exactly the vector class the issue exists to close, for every role.
- **Fix expected:**
  - Match a long option by abbreviation. Block any word `--<name>[=...]` where `<name>` is a prefix of a dangerous
    option name (`exec`, `upload-pack`, `receive-pack`, `extcmd`, `open-files-in-pager`, `template`,
    `compress-program`). Do the same for `rg --pre`; ripgrep does not abbreviate, but the check costs nothing.
  - Add the abbreviated forms above to criterion 5b's tests.
  - Leave the global `--git-dir`, `--work-tree` and `--exec-path` as they are: git.c does not abbreviate global
    options, and the current prefix checks are already stricter.

### B2 (blocking): `issue pull-requests` is not a leaf, so every role gets `link` and `unlink`

- **Where:** `crates/fogon-core/src/factory/domain/permissions.rs:84` (`GRANTABLE_MULTICA`) and the common list in the
  five `ROLE.md` headers.
- **Issue:** `multica issue pull-requests --help` (0.11.1) lists the subcommands `link` and `unlink`. The spec
  requires every catalog path to be a leaf ("checked by the Developer against `multica <path> --help`"). That
  invariant is what makes "a word after the path is an argument" safe. The spec granted this path to every role as
  read-only, but `multica issue pull-requests X unlink <pr>` is now allowed for every role. A role could unlink the
  PR that a merge or wakeup flow relies on, or link a foreign PR to an issue. The PR also says the leaf check was not
  done.
- **What I checked:** I ran `--help` on the other 23 catalog paths; none has subcommands.
- **Fix expected:**
  - Make `issue pull-requests` a read-only grant. The simplest way: the guard refuses `link` or `unlink` as the word
    after `issue pull-requests`, with a test. Alternatively, drop the path from the catalog and from the common list.
  - Add the CLI version (0.11.1) to the catalog's doc comment, as the spec requires.

### N1 (non-blocking): the rollout pre-check should also list `gh alias` and `gh extension`

A `gh alias` or extension planted before the fix survives it, the same way a `gh config` value does. Add
`gh alias list` and `gh extension list` (both must be empty or expected) to criterion 11's pre-check.

### N2 (non-blocking): criterion 11 is still pending

As agreed at design review (F6), approval also needs the per-role refusals from the installed guard, the
`git config --get safe.bareRepository` result and the `gh config list` pre-check in the PR description. This is not
the reason for this rejection, but it is still required at the next round.

### N3 (non-blocking, carried): follow-ups

The Chief of Staff should file:
- a narrower Multica token;
- F4: workflow moves and rejection counters;
- F5: pinning `repo checkout`;
- write-through-argument options.

---

# Round 2 (head `a2a23dc`, code `f144882`)

Result: **no blocking code finding. On hold for criterion 11**, which only the human can run. A question went to the
Chief of Staff.

## Scanners (CI, head `a2a23dc`)

| Scanner | Run | Outcome |
| --- | --- | --- |
| gitleaks | 47688391645 (job 146205068164) | pass |
| semgrep `p/default` | 47688391645 (job 146205068183) | pass |
| trivy | 47688391645 (job 146205067992) | pass |

DevOps reported that the quality workflow passed on `f144882`. On `a2a23dc`, which only adds a review document, it was
still running when I checked.

## B1: fixed

`names_option` blocks a long option whose name is a prefix of a dangerous option, or extends one (`--upload-pa=`,
`--exe`, `--templ=`, `--compress-prog=`, `--pr=`). It applies to both T1 (git) and H1 (`rg`, `sort`). It is broader
than strictly needed, for example the bare `--e`. That is acceptable fail-closed behavior. The tests include the
abbreviated forms from round 1, plus `git push --rece=` and `git --exec-pa=`.

## B2: fixed

`check_multica` refuses `link` or `unlink` anywhere after `issue pull-requests`, so it also catches them after flags
(Cobra finds subcommands after it strips flags). I checked CLI 0.11.1:
- `link` and `unlink` have no aliases;
- prefix matching is off (`issue pull-requests lin --help` prints the parent's help).

The catalog's doc comment records CLI 0.11.1 and this exception. Tests: both word orders, for every role.

## Open: criterion 11 (F6, N2)

The design approval and the spec (criterion 11) make the real check of the installed guard a condition of this
approval. It is not yet in the PR. The check needs:
- the new binary installed on the agents' machine;
- `fogon permissions install`, run by the human;
- the `gh config list`, `gh alias list` and `gh extension list` pre-check.

The Developer cannot do this, and neither can DevOps.

---

# Round 3 (head `84a12be`): approved

## Scanners (CI, head `84a12be`)

| Scanner | Run | Outcome |
| --- | --- | --- |
| gitleaks | 47688487425 (job 146205368900) | pass |
| semgrep `p/default` | 47688487425 (job 146205369056) | pass |
| trivy | 47688487425 (job 146205368673) | pass |

The quality workflow, run 47688487424, also passes: architecture, coverage, deny, lint and test.

## Criterion 11: recorded on the issue by the human (2026-12-06 20:40)

- The human installed a release built from `84a12be` (merged with develop): `/usr/local/bin/fogon`, root:wheel 0755.
- `fogon permissions install` ran, and `fogon permissions check` returned exit 0.
- The installed hook ran 17 events for each of the 5 roles, with no unexpected result. Refused: `agent update`,
  `agent get`, `daemon stop`, `workspace list`, the override flags, the `MULTICA_SERVER_URL=` prefix, `env`, `&&`,
  `xargs`, the quoted form, `gh config set browser`, `gh browse` and `--allow-external-file`.
- The pinned git env is in every `settings.json`.
- `gh config get` is empty for `browser`, `editor`, `pager` and `http_unix_socket`.

## Independent check, in this CISO session under the installed guard

- `git config --get safe.bareRepository` prints `explicit`, and `core.fsmonitor` prints `false`. So E1 reaches the
  session.
- These are refused, with the expected reasons:
  - `multica agent get <id>`: `multica subcommand not allowed for this role`;
  - `git ls-remote --upload-pa=false .`: `git option runs another command` (B1, live);
  - `gh alias list`: `gh aliases and extensions run other commands`.

## Remaining (non-blocking)

- **N1.** `gh alias list` and `gh extension list` were not in the evidence, and the guard now refuses them for agents.
  A `gh` alias or extension planted before this fix would still run as `gh <name>`. The human should run both once on
  the agents' machine as user `fogon`; both should be empty. There is no sign of tampering: the `gh config` values are
  empty.
- **N3 (carried).** The Chief of Staff should file the follow-ups:
  - a narrower Multica token (residual risk: `make`/`docker`/stack commands);
  - F4: workflow moves and rejection counters;
  - F5: pinning `repo checkout`;
  - write-through-argument options;
  - the flaky timing tests (DevOps N-F1).
