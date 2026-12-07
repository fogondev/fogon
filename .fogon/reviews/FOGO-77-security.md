# FOGO-77 security review (CISO)

## Pass 2 (head `d637a4d`, PR #58): **approved**

- Threat model: `.fogon/reviews/FOGO-77-design.md` (pass 3, spec revision 6 on `fogon/FOGO-74`, `8d00330`), the
  FOGO-74 design review, and `.fogon/reviews/FOGO-86-security.md`.
- QA report: none. This task adds the QA gate itself, so it went `integration -> security_review` under the old
  workflow.
- Result: **approved**. 0 blocking findings, 3 non-blocking.
- Pass 1 of this gate (head `7097f2d`) was approved too. The human did not merge it because FOGO-80 N1 was still
  open. That report was dropped from the branch when the Developer rebased onto `develop`. Its verdict is in the
  issue comments.

## Scanners (CI `security` workflow, run 47733844547, head `d637a4d`, success)

| Scanner | Job | Result |
| --- | --- | --- |
| gitleaks | 146349158190 | pass |
| semgrep (`p/default`) | 146349158421 | pass |
| trivy | 146349158306 | pass |

Run 47733844639 passes too: lint, test, coverage, architecture and deny. There are no high or critical results and
no new dependencies; the only `Cargo.toml` change is the `test-qa-source` feature and its `[[test]]` entries.

## Preconditions and carried findings, re-checked against the code

| Source | Finding | State in this PR |
| --- | --- | --- |
| FOGO-77 design pass 3 | FOGO-86 (guard keys) merged before FOGO-77 | Done: PR #59 merged 2026-12-07T01:42Z, and `develop` is an ancestor of the head |
| FOGO-80 N1 / FOGO-76 N4 | QA can author the checkout it builds | Fixed: behavior 11, see below |
| FOGO-80 N2 | rename out of `.fogon/tmp/` passes the clean check | Fixed: `workspace.rs` uses `--porcelain=v1 -z --no-renames`, and `is_qa_path` no longer strips quotes |
| FOGO-80 N3 | evidence directories created through symlinks | Fixed: `evidence.rs` `make_dirs` checks one component at a time; tested |
| FOGO-80 N4 | `build.log` not normalized | Fixed: `normalize_log` maps the clone, `--repo`, `{cargo_home}`, `{rustup_home}`, `{tmp}` and `~` |
| FOGO-77 security N1 | `--repo .` in the report template | Fixed: `roles/qa/ROLE.md` lines 49 and 94 |
| FOGO-77 design N3, N6 | agent mentions; QA files are data | Fixed in the QA, CISO and Developer role documents |
| FOGO-77 design N8 / FOGO-86 N2 | attachment file names | Accepted with a reason, see N2 below |
| FOGO-77 design N9 | `-o` in a bundle of short options | Fixed in FOGO-86's guard, with a test |
| FOGO-80 N5, N6 | cleanup on Ctrl-C; PID reuse | Not part C; still with the human |

## Review against behavior 11

- **URL anchor.** `machine_home` (`crates/fogon-cli/src/qa.rs`) reads only `$HOME/.fogon/factory.yaml`, resolves no
  token, and never reads `./factory.yaml`. A test proves this.
  - `qa run` with the global `--config` or `--state` exits 2.
  - `is_canonical_url` accepts only `https://github.com/<owner>/<name>` with `[A-Za-z0-9._-]` parts. It refuses
    credentials, a port, a query, `..` and other hosts.
  - QA cannot change `HOME` (assignments are allowlisted) or write `~/.fogon` (a protected location).
- **Tip and clone.** `crates/fogon-qa-runner/src/source.rs`:
  - The tip comes from `ls-remote` as exactly one full SHA. The clone fetches that SHA.
  - Every git call uses `/usr/bin/git` with a cleared environment, a temp `HOME`, `GIT_CONFIG_GLOBAL=/dev/null`,
    `GIT_CONFIG_NOSYSTEM`, no terminal prompt, `core.hooksPath=/dev/null`, `fsmonitor=false` and
    `protocol.file.allow=never`.
  - The scratch directory is made with an exclusive create, mode 0700, in the canonical system temp directory.
  - The local-path escape hatch (`allowing_local_paths`, `FOGON_TEST_QA_SOURCE`) exists only with the
    `test-qa-source` feature and `debug_assertions`. QA cannot set that variable: the guard allows only listed
    assignments.
- **Reachability and checks.** `provision.rs` does the following, in order:
  - checks `merge-base --is-ancestor` against the recorded SHA, never a ref;
  - refuses build files under `.fogon/`;
  - checks out detached;
  - requires `HEAD == --commit` and an empty status (ignored files included) before the build.
  - After the build, `unchanged` compares `HEAD`, the tree and the status (only `target/` is allowed). A change
    exits 4 and runs no scenario.
  - The `test-credential-store` check now runs on the clone, not on QA's checkout.
  - A short `--commit` fails closed, because `HEAD` is the full SHA.
- **What gets built.** `build_all` builds only `checkout.clone.path()`. QA's `--repo` and `--base` are read only for
  scenarios, seeds and scripts, under A1's confinement.
- **Sweep.** `sweep_clones` removes only real directories with the runner's prefix, owned by the user, mode 0700, with
  a dead or missing owner past the grace period. The emulator match now also accepts a binary inside a clone
  directory, under the same prefix rule.
- **Guard.** The QA front matter has `git_scope: workdir` and the read-only `gh` list. FOGO-86 reviewed and merged
  the guard. The `fogon qa run` entry is unchanged from pass 1: exact `qa run`, not by path.
- **Roles.**
  - QA never pushes; it attaches the report and the bundles to its verdict.
  - The CISO's and the Developer's `multica` lists gain exactly `attachment download`, with `--output-dir` confined
    by the guard.
  - The CISO's import steps check names, UTF-8, size and that there is one report, and treat QA's files as data.
  - DevOps, QA and the Chief of Staff carry the gate changes, and infrastructure tasks still skip QA.

## Non-blocking findings

- **N1, `ls-tree` output is quoted.** `fogon_files` (`source.rs:222`) parses `git ls-tree -r --name-only` without
  `-z`. Under `core.quotePath`, a path with a non-ASCII or special character is printed in quotes with escapes, for
  example `".fogon/\303\251/build.rs"`. Its last component then reads `build.rs"`, and `buildable_under_fogon`
  misses it. This check is defense in depth only, because QA cannot write to `fogon/*` or `develop`.
  - **Fix:** use `ls-tree -r -z --name-only` and split on NUL. Add a test with a non-ASCII directory.
- **N2, attachment file names (design N8, FOGO-86 N2): accepted.** I could not read the CLI's download code: my
  guard refuses `multica attachment`, and the binary strings show only `runAttachmentDownload`. The reason I accept
  it:
  - QA's only upload path is `multica issue comment add --attachment <local path>`.
  - The CLI checks that path stays inside the workdir (`ensureAttachmentWithinWorkdir`) and sends the local file's
    base name, which cannot contain `/`.
  - QA has no network tool to upload any other way.
  - The CISO checks names after the download.

  The Developer's role has no name check. Add one line to `roles/developer/ROLE.md`: before reading, list
  `.fogon/tmp/qa-import/` and stop if any name falls outside the two patterns. When the CLI's source can be read,
  confirm that the download uses only the base name.
- **N3, scenario paths in the bundle.** `write_bundle` puts each scenario path into a heading exactly as QA passed it.
  An absolute path puts the agents' username into a file the CISO commits to a public repository. Run the heading
  through the same `Normalizer`: `{repo}`, `~`, and the run directory.

## Reflection

At pass 1 I reviewed only what the diff changed, and missed the precondition that FOGO-80 N1 placed on this issue.
This time I started from the table of every finding tied to FOGO-77, across the FOGO-74, FOGO-76, FOGO-80 and
FOGO-86 reviews, and checked each one against the code before reading the rest.
