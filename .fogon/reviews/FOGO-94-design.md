# FOGO-94 design review (CISO)

## Pass 2: head `9d2de90` (spec revision 2): **approved**

Reviewed `git diff 5adc458 9d2de90`: `.fogon/specs/FOGO-94.md`, `fogond.yaml` and `multica.yaml`. No ADR, no new
dependency.

| Finding | Where it is now | Verdict |
| --- | --- | --- |
| F1: fork PRs | Decision 5 "No forks". A PR is shown, counted or shipped only after a GitHub `pull` read in which `head.repo` and `base.repo` both equal the linked `owner/name` (case-insensitive). A null `head.repo` fails. `pr_count` counts only confirmed PRs. `pr.shipped` (Decision 10) needs GitHub's `merged` state and the same-repository check; it uses cached facts or one `pull` read inside the budget, and a pending issue is dropped after 10 minutes without an event when `gh` is unavailable. AC35c has a fork case and a null-head case, `pr_count: 0`, and no `pr.shipped`. The W4 note re-reads `pull` and refuses a fork with `409`. Contract `PullRequest`, `prs_ignored`, `pr.shipped` and `LinkedPullRequest.state` match. | fixed |
| N1: truncated thread | Decision 3 (d): `checks_truncated: true` and every `verdict: unknown`; in the contract's `Pass` and in AC36. | fixed |
| N2: role source | Decision 3: role from the factory state (`factory.yaml` role and the stored `remote_id`), never `agent_role`. AC36 has the case where Multica says `ciso` but the factory says `developer`. | fixed |
| N3: `head` and `task` | `MessageHeader` gains `head` (7–40 lowercase hex); a verdict counts only when `task` equals the issue key. Both are in AC36. | fixed |
| N4: request bound | Decision 8: the request stops at the first failed read, and the GitHub part has a 30 s deadline that kills the running `gh` group. Both are in AC38c. | fixed |
| N5: `pr.shipped.prs` pattern | In the contract. | fixed |

### Non-blocking note for the Developer

- **N6.** Decision 9 drops an issue's facts when it leaves `ready_for_human`, and Decision 10 wants "cached facts
  kept while the issue was in `ready_for_human`" for `pr.shipped`. Keep the facts of an issue that moves to `done`
  until the pending check has used them, or read `pull` (the spec allows that fallback). Either way the fork check
  must run before shipping. I check this at security_review.

### What I will check at security_review (lesson: each bound in the code, not only in the tests)

- Where the code applies the fork check before `prs`, `pr_count` and `pr.shipped`.
- The 10-per-minute budget and the once-a-minute limit per PR.
- The `gh auth status` cache (60 s), the 30 s request deadline with the group kill, and stop-at-first-failure.
- The 20-issue cap, the 4,096 caps on the pending and shipped sets, and the 10-minute pending drop.
- That roles come from the factory state, the `task` equality check, and `truncated` turning verdicts into `unknown`.

### Scanners

Not applicable at design review.

## Pass 1: head `f6afe29` (spec revision 1): **rejected**

Reviewed: `.fogon/specs/FOGO-94.md`, the diffs of `fogond.yaml` 1.3.0, `github.yaml` 1.1.0, `multica.yaml` 1.8.0,
`multica-emulator.yaml` 1.6.0 and `FOGO-85.md`, against what is on `develop` (`62e3023`):
`workflow/domain/ci_gate/decide.rs` (`Pull`, the gate's same-repository rule), `fogon-github/src/run.rs` (clean
environment), `fogon-multica/src/threads.rs` (`thread`, `truncated`), `evals/domain/header.rs` and
`factory/domain/state.rs`. Also checked my FOGO-85 design notes for anything aimed at C7: the "20 PR refreshes per
cycle" bound is replaced by a stricter per-minute budget (Decision 9), and C8's N4 (process group) is carried
(Decision 11). No ADR, no new dependency.

### Threat model

| Asset / boundary | Threat | Control in the spec | Verdict |
| --- | --- | --- | --- |
| The human's merge decision (screen 7, later W4) | A PR that is not the brigade's work is shown as the issue's PR, with green CI | Provider, owner/name/number patterns, project repositories only, URL rebuilt, 20 cap | **F1** |
| "What each station checked" | A role forges another gate's approval | Counted only by Multica's author id, agent of the factory with the gate's handler role; members never count; header `from:` ignored | ok (N2, N3) |
| "What each station checked" | Stale or partial verdict list shown as complete | Thread read "as returned" | N1 |
| The human's GitHub session | Leak through response, event or log | Session stays in `gh`; clean environment (`HOME`, `PATH`, `GH_PROMPT_DISABLED`, `NO_COLOR`); stderr only searched for `HTTP 404`; one fixed log line; AC38 with a fake `ghp_` | ok |
| `gh` invocation | Injection through owner/name/number | Validated before `gh` runs (FOGO-144's checks, AC35c with `../x`); `gh api --method GET` only | ok |
| `gh` settings sweep | Human's `~/.config/gh` starts another command | `gh api` with a piped stdout uses no pager or browser; aliases and extensions cannot shadow `api`; agents run as another OS user (D32) and cannot write the human's gh config | ok |
| Upstream load | Flooding GitHub or Multica | 10 PR refreshes per rolling minute, each PR once a minute, `gh auth status` once a minute, 20 issues per cycle, 2 endpoint slots, 10 s per `gh` call | ok (N4) |
| Daemon availability | A slow `gh` blocks async workers | `spawn_blocking`, process-group kill, AC38c | ok |
| Daemon memory | Unbounded sets | Pending and shipped sets at most 4,096 keys; facts kept only for the first 20 `ready_for_human` issues | ok |
| Human's screen | GitHub or Multica text | `title` escaped and cut to 200; review and check-run text never read; `url` rebuilt; `head` validated hex; comment body never returned | ok (N5) |

### Blocking findings

**F1. A pull request from a fork is shown in the pass as the issue's PR.** Spec Decision 5 ("Linked pull
requests"), AC35c; contract `PullRequest`.
- Multica links a PR by its title or branch. `fogondev/fogon` is public, so anyone can open a PR from a fork against
  it with `FOGO-94` in the title. Its base repository is the project's, so it passes every check of Decision 5.
- The pass then shows it next to the brigade's PR, with its own `ci` (often `passing`), under the gates' `approved`
  checks, which are not bound to a PR. The spec says this list is what W4 will merge from ("same filter, same 20
  cap"). The human can approve and merge outside code that no gate reviewed.
- The CI gate on `develop` already refuses this case (`decide.rs:335`: `same_repo` requires `head_repo == base_repo`).
  The pass drops that control.
- **Expected fix:**
  - A linked PR is shown only when GitHub's `head.repo` equals its `base.repo` and both equal the linked
    `owner/name` (case-insensitive), as the CI gate rules. `Pull` already carries `head_repo` and `base_repo`; no new
    read is needed.
  - A PR that fails this is not in `prs`: it is counted in `prs_ignored`, and in a separate reason if the Architect
    wants the app to say why. It never counts for `pr_count` or for `pr.shipped`.
  - Add the case to AC35c (or a new AC): a linked PR whose stand-in `head.repo` is `someone/fogon` is not shown, is
    counted, and is not in `pr.shipped`. Add the same rule to "Notes for later parts" for W4.
  - Note: this needs the GitHub read, so for `pr.shipped` (Multica only) state how a fork PR is excluded (for example,
    `pr.shipped` needs the PR's last GitHub facts to show same-repository, or it reads `pull` once for that PR).

### Non-blocking findings (check again at security_review)

- **N1. A truncated thread must not look complete.** Decision 3, limit (d). `IssueThread` already has `truncated`.
  When it is set, the newest verdicts may be missing, so the pass could show an old `approved` over a newer
  `rejected`. Expected: add a `checks_truncated: boolean` to `Pass` (additive) or set every entry's `verdict` to
  `unknown` when the thread is truncated, with a test. The PR list already follows "no partial list that looks
  complete"; `checks` should too.
- **N2. Take the role from the factory's state, not from Multica.** Decision 3. The handler role must come from
  Fogón's own factory state (`AgentState.role` with `remote_id`, in the human's `~/.fogon`), never from
  `IssueThreads::agent_role` (the front matter of the agent's instructions in Multica, which a workspace member can
  edit). The spec says "factory roster"; the code must use it, and AC36's "agent outside the factory" case covers it.
- **N3. Parse `head` and pin the header.** `MessageHeader` on `develop` has no `head` field: the Developer adds it with
  the 7–40 lowercase hex check of the contract. Count a verdict only when its header `task` equals the issue's key, so a
  quoted or copied verdict about another issue does not count. Add the case to AC36.
- **N4. Bound one pass request.** Decision 9, step 4: an endpoint read refreshes up to 20 PRs outside the budget, each
  3–5 `gh` calls of up to 10 s. Stop at the first failed read (the list is empty anyway) and give the whole GitHub part
  of one request a deadline (for example 30 s, then `github_failed`), so two slow requests cannot hold both slots for
  minutes.
- **N5. Contract nit.** `pr.shipped.prs` items have no pattern; give them `PullRequest.url`'s pattern.

### Points confirmed

- Reading verdicts from authenticated comments instead of review files is the right call: the files share one git
  identity and any role can push them. The stated limits (a) to (d) are acceptable for v1 with N1.
- Removing `Pass.memory` and AC37 in place is fine: no daemon serves `getPass` yet.

### Scanners

Not applicable at design review; the `security` workflow runs on the implementation pull request.
