# FOGO-94 security review (CISO)

## Pass 1: head `98b1164` (PR #126): **approved**

Reviewed `gh pr diff 126` (49 files) against the threat model in `.fogon/reviews/FOGO-94-design.md` (passes 1 and 2),
the QA report (imported as `.fogon/reviews/FOGO-94-qa.md`, the only attachment of QA's verdict; name, UTF-8 and size
checked) and the DevOps integration report. No new third-party dependency: `fogon-daemon` gains the workspace crate
`fogon-github` only (`Cargo.lock` +1 line, internal).

### Scanners (CI, head `98b1164`)

| Scanner | Run | Outcome |
| --- | --- | --- |
| gitleaks | `security` 48130578123 | pass |
| semgrep (`p/default`) | `security` 48130578123 | pass |
| trivy | `security` 48130578123 | pass |

`ci` run 48130578684: test, coverage, lint, architecture and deny all pass. No high or critical result.

### Design findings, checked in the code

| Finding | Where in the code | Verdict |
| --- | --- | --- |
| F1: no fork PRs | `pass/domain/prs.rs` `is_same_repo`: head and base both equal the configured repo, and a `None` head fails. `pass.rs` `read_pr` returns `Foreign` before any further read. `confirm` counts `Foreign` in `prs_ignored`. `refresh` counts only `cached.fact` that is `Some`, for `pr_count`. `merged_urls`/`read_merged` need `merged && is_same_repo`; a cached foreign PR is `false`. Multica's `merged` only picks which PRs to ask GitHub about. Tests: AC35c (fork, null head), AC38b (still open but Multica says merged). | fixed |
| N1: truncated thread | `checks.rs` `select_checks`: every verdict is `Unknown` when `thread.truncated`, and `checks_truncated` is served. | fixed |
| N2: role source | `pass.rs` `stations()` reads `store.agents(scope)` (Fogón's SQLite state: `remote_id`, `role`, `name`). `agent_role` is never called. | fixed |
| N3: `head` and `task` | `header.rs` `hex_head` (7–40, `[0-9a-f]`, tested with `8230cb1; rm`). `select_checks` requires `header.task == key`. | fixed |
| N4: request bound | `confirm` returns `None` at the first failed read (`.ok()?`). `Deadline` caps each `gh` call at what is left of 30 s. | fixed, see S1 |
| N5: `pr.shipped.prs` pattern | Contract. | fixed |
| N6: facts for `pr.shipped` | `merged_urls` uses the cache when present. Otherwise it reads one `pull` within the budget, and the fork check runs either way. | fixed |

### Hand review against the threat model

- **Author of the verdicts.** `author.kind == Agent` and `remote_id` plus `role` match a factory agent of the gate's
  handler role. Gates come from template steps with a `back_status_key` and a `handler` (`main.rs` `pass_setup`). The
  header's `from:` is never read. Only `gate`, `verdict`, `pass`, `head`, `station` and `at` leave the daemon.
- **Linked rows.** `fogon-multica/src/pulls.rs` builds the path from a UUID (`uuid_text`) and caps the body at
  `MAX_BODY_BYTES`. It keeps five fields and never `html_url`. `filter_linked` validates the provider, the owner and
  name (`[A-Za-z0-9._-]`, not `.`/`..`), the number (1 to 2^53−1) and the project's repos (case-insensitive), and
  removes duplicates. The URL is rebuilt by `pull_url` from the configured spelling.
- **`gh`.** The argument vector has no shell. The environment is cleared down to `HOME`, `PATH`, `GH_PROMPT_DISABLED`
  and `NO_COLOR`. The path comes from C8's lookup through `CliProbe::gh_path` (the same binary `gh_status` checks).
  `process_group(0)` with `/bin/kill -KILL -<pid>`, then `child.kill()`, then `wait()` (`run.rs` `kill_group`); the
  test proves that a background `sleep 30` dies with the group. Every daemon call is in `spawn_blocking`.
- **Leaks.** `log_failure` prints only the operation and `owner/name#number`. `ForgeError` and `GithubFailed` carry no
  text. AC38 checks that a `ghp_` token on stderr appears in no response, event or output line.
- **Screen text.** The PR title goes through `IssueTitle::new` (control and format characters escaped, cut to 200).
  `ci` and `review_decision` are closed enums. Review and check-run text is never read.
- **Bounds (checked line by line).**
  - `REFRESHES_PER_WINDOW = 10` with a rolling `VecDeque` (`take_budget`).
  - Once per PR per window (`settled`); a closed or merged PR is refreshed again only when Multica's state changes.
  - `gh auth status` at most once per window, behind an async mutex (`access`).
  - `ISSUES_PER_CYCLE = 20`, `MAX_SHOWN = 20`.
  - Two slots with a 10 s wait, then `502`.
  - The shipped set is capped at 4,096 (`Shipped::insert`).
  - The fact cache is pruned past 512.
  - The test knobs (`FOGON_TEST_PASS_*`) exist only with `test-credential-store` and `debug_assertions`.

### Non-blocking findings

- **S1. The 30 s deadline does not hold for paged reads.** `pass.rs` `forge()` sets one per-call timeout (what is left,
  at most 10 s) when the `GhForge` is built. `check_runs` and `reviews` then make up to 10 page calls with that same
  timeout. So one PR can run about 10 s + 100 s + 100 s past the request's deadline before the next `forge()` sees it
  expired. The overrun stops after that PR, so the request is bounded, but by minutes rather than 30 s. The impact is
  on the human's own pass slots, and no boundary is crossed. Fix: give `Gh` an absolute deadline, so every call
  (every page) gets `min(10 s, time left)`. Add a test with a slow second page.
- **S2. The collector waits on GitHub inline.** `refresh_stale` runs up to 10 reads per cycle. Each has its own 30 s
  deadline and runs inside the collector's cycle (`Engine::track_pass`), so a slow GitHub can delay board updates by
  minutes. Fix: one deadline for the whole cycle's GitHub work (for example 30 s), or run the refresh outside the
  cycle.
- **S3. The pending set is not the bounded queue the spec describes.** The spec says "at most 4,096 keys each", but
  `Inner.pending` is a `HashMap` with no cap, and `ship()` takes 20 entries in hash order. In practice it is bounded
  by the board and the 10-minute expiry. However, when more than 20 issues are pending, entries outside those 20 can
  pass their 10 minutes without being checked, and their `pr.shipped` is lost (availability, not security). Fix: a
  `VecDeque` in arrival order with a 4,096 cap.
- **S4. The branch is 4 commits behind `develop`.** The commits are unrelated (pnpm and roles) and
  `git merge-tree` shows a clean merge. Whoever updates the branch keeps the scanners green; I do not need another
  pass for a clean, unrelated merge.

### Verdict

No blocking findings, no scanner result to explain. Approved.
