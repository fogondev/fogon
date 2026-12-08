# FOGO-94: fogond C7 — the pass (PRs, CI, reviews, gate verdicts)

Part C7 of FOGO-85. The design is `.fogon/specs/FOGO-85.md` ("7. The pass", "Collector", "Kitchen state",
"Orchestrator and GitHub operations"), the contract `.fogon/contracts/fogond.yaml` (`getPass`, `x-fogon-part: C7`;
schemas `Pass`, `PullRequest`; events `pass.changed`, `pr.shipped`) and ADR 0015 (accepted, D58), Decision 5. This file
does not repeat them. It records how C7 fits what is on `develop` (C1 to C5, CH1, and FOGO-143/144's `fogon-github`),
and it settles what the parent spec left open or what changed since it was written. Where this file and FOGO-85
differ, this file is the newer one; FOGO-85 is updated in the same PR.

Revision 2 (2026-12-08): the CISO's design review pass 1 (`.fogon/reviews/FOGO-94-design.md`). F1: a linked PR is
shown, counted and shipped only when GitHub confirms its head and base are the linked repository (no forks). N1: a
truncated thread makes every verdict `unknown` and sets `checks_truncated`. N2: roles come from Fogón's factory state.
N3: a verdict counts only with `task` equal to the issue key; `MessageHeader` gains `head`. N4: the GitHub part of one
request stops at the first failed read and has a 30 s deadline. N5: `pr.shipped.prs` items carry the URL pattern.
Revision 1 (2026-12-08).

## Problem

Screen 7 ("the pass") is where the human decides to merge. It must show, for one issue, its pull requests as GitHub
sees them now (state, head, CI, reviews) and what each gate of the brigade said. The daemon has the board, the event
stream and the line, but nothing reads linked PRs, nothing asks GitHub, and the service board's `pr_count` is always
`0`.

## Scope

- `fogon-core`: a new context `pass` (as C5 added `line`): the CI roll-up, the review decision, the selection of gate
  verdicts from an issue's comments, the linked-PR filter, and the change detection behind `pass.changed`. Pure,
  tested with fixtures. The existing GitHub port (`workflow::application::Forge`, FOGO-143) gains one read
  (`reviews`) and `Pull` gains `title`.
- `fogon-github`: the reviews read and `title`; its runner starts `gh` in its own process group and kills the group
  at the deadline (carries C8's CISO N4).
- `fogon-multica`: `listIssuePullRequests` (`multica.yaml` 1.8.0); `fogon-multica-emulator` serves it from the seed
  (`multica-emulator.yaml` 1.6.0).
- `fogon-agent-cli-emulator` (the `gh` stand-in, dev tool): `title` in `pulls/{n}`, `pulls/{n}/reviews`, and
  `auth status --hostname github.com` (exit code from its state).
- `fogon-daemon`: `GET /v1/issues/{key}/pass`, the collector's PR refresh for `ready_for_human` issues with
  `pass.changed` and the service's `pr_count`, and `pr.shipped`.

## Non-goals

- The `memory` member of the pass and AC37: **withdrawn by D63** (see Decision 4).
- The GitHub REST backend and the `github_method` setting (G2 FOGO-101, G1 FOGO-100). C7 has one backend, `gh`.
- Merge (W4, FOGO-105) and send back (W2). C7 only builds what they read: the linked PRs and the shipped de-duplication.
- Commit statuses (`/commits/{sha}/status`): not read, as the CI gate decided (FOGO-143, CISO F1). A repository whose CI
  reports only commit statuses shows `ci: none`.
- `review_required`: needs the branch's rules or GraphQL; the value stays in the contract's enum for later.
- Review files under `.fogon/reviews/` are not read (see Decision 3). No `contents` read is added to `github.yaml`.
- No migration, no new table: everything C7 keeps is in daemon memory.

## What is on `develop` that C7 builds on (checked 2026-12-08, `62e3023`)

| Built | Where | What C7 does with it |
| --- | --- | --- |
| The `Forge` port (`pull`, `required_checks`, `check_runs`), `ForgeError`, `Pull`, `CheckRun` | `fogon-core/src/workflow/application/ci_gate.rs`, `workflow/domain/ci_gate/` (FOGO-143) | The pass uses the same port: one GitHub port for the whole product. Adds `reviews(repo, number)` and `Pull.title` (Decision 2) |
| `GhForge`: `gh api --method GET <path>`, clean environment, 8 MiB cap, 404 detection, owner/repo/SHA checks, check-run paging | `crates/fogon-github` (FOGO-144, PR #109) | Reused as is for `pull` and `check_runs`; gains `reviews`, `title`, the process group and a 10 s timeout in the daemon (`with_timeout`) |
| The `gh api` stand-in (`pulls/{n}`, `check-runs`, annotations) | `fogon-agent-cli-emulator/src/gh_api.rs` | Gains `title`, `reviews`, `auth status` |
| `CliProbe::gh_status` (`gh auth status --hostname github.com`, exit code only, process group, 10 s) | `fogon-host-runtime/src/gh_status.rs` on `fogon/FOGO-95` (C8, in `ready_for_human`) | The pass's availability check (Decision 8). C7 starts coding after C8 is on `develop` (see "Prerequisites") |
| `IssueThreads::thread` (issue comments with `Author { kind, id }`, unfolded) and `MessageHeader::parse` (`kind`, `gate`, `result`, `transition`) | `fogon-multica/src/threads.rs`, `fogon-core/src/evals/domain` | The source of "what each station checked" (Decision 3) |
| The brigade's workflow template (`TemplateStep { status_key, handler, back_status_key }`) and `StageRules.gates` | `fogon-core/src/factory/application/pack.rs`, `metrics/domain/stages.rs` | Which steps are gates and which role handles each |
| `Engine::cycle`, `Snapshot`, the board's `pass` list (`ready_for_human`, oldest first), the `EventLog` | `fogon-daemon/src/engine.rs`, `fogon-core/src/metrics/domain/events.rs`, `metrics/domain/board.rs` | The PR refresh runs after the diff events of a successful cycle, like the line's tracker, over the first 20 of the `pass` list. `Snapshot` gains each issue's remote id (or a read-only accessor), as C5 added it for runs |
| The line's read slots (`ON_DEMAND_READS = 2`, 10 s wait, `502 orchestrator_unavailable` when none frees) | `fogon-daemon/src/engine.rs` | The pass endpoint has its own two slots with the same rule |
| `escape_hidden` and the title cut of C2 | `fogon-core/src/shared/domain` | PR titles: hidden characters escaped, cut to 200 |

## Prerequisites

- C3 (FOGO-90): done. FOGO-144 (PR #109, `fogon-github`): merged.
- **C8 (FOGO-95), merged first.** C7 reuses its `gh_status` and its `gh` lookup (`CliProbe`, absolute `PATH` entries
  only) instead of writing a second `gh auth status` runner (the human's rule on C8: never duplicate `gh` code). C8 is
  in `ready_for_human`; if it is still open when C7 is promoted, the Chief of Staff holds C7 until it merges. C7 may
  make `lookup::find("gh")` reachable through a `CliProbe::gh_path()` accessor (about 5 lines) so the daemon builds
  `GhForge` with the same path `gh_status` checked.
- Contract versions follow `develop` at merge time (the human's note on this issue): `multica.yaml` 1.8.0,
  `multica-emulator.yaml` 1.6.0, `fogond.yaml` 1.3.0, `github.yaml` 1.1.0, or the next free minor of each if another
  part took them first; the PR says which.
- The PR title and body name only FOGO-94, never FOGO-85 (Multica would move the parent to `done` on merge).

## Decisions this file settles

### 1. `gh api` over REST, not `gh pr view --json`

ADR 0015 Decision 5 chose "the human's `gh` CLI" and listed `gh pr view --json ...` as an example. FOGO-144 has since
built `fogon-github` on `gh api --method GET <REST path>` against `.fogon/contracts/github.yaml`. C7 keeps that
transport:

- one runner, one contract, one stand-in, already reviewed by the CISO (FOGO-144);
- G2's REST backend (FOGO-101) reads the **same** paths with another credential, so AC65 ("the same pass fixture gives
  the same response with either backend") holds by construction;
- `gh pr view --json` would tie Fogón to `gh`'s own field names (the ADR's listed con) and to GraphQL.

Cost: `reviewDecision` is GraphQL-only, so C7 computes the decision from the REST reviews (Decision 7) and never
reports `review_required`. This is within the ADR's chosen option (the `gh` CLI, no token in Fogón), so no ADR change.

### 2. One `Forge` port

FOGO-85 said C7 adds "a `Forge` port in `fogon-core`"; FOGO-143 added it first. C7 extends it rather than adding a
second GitHub port:

```rust
// fogon-core/src/workflow/application/ci_gate.rs (existing trait, one method added)
async fn reviews(&self, repo: &str, number: u64) -> Result<Vec<Review>, ForgeError>;
// Review { id: u64, user_id: Option<u64>, state: String }   (in workflow::domain::ci_gate, next to Pull)
// Pull gains `title: Option<String>`.
```

The gate's test fakes gain the method (returning an empty list). Moving `Forge` out of `workflow` into `shared` is not
done here: it would touch every gate file for no behavior.

### 3. "What each station checked" comes from the gates' verdict comments, not from review files

FOGO-85 said: parse the newest `## Pass <n>: head \`<sha>\`: **<verdict>**` heading of each
`.fogon/reviews/<KEY>-<gate>.md` on the issue's branch. Checked on `develop`: the review files do not share a format.
`FOGO-91-design.md` uses that heading; `FOGO-92-design.md` uses `# Pass 3: approved`; `FOGO-92-integration.md` writes
`Result: **approved**` in a paragraph; `FOGO-92-security.md` puts the verdict in its title; `FOGO-92-qa.md` has no
verdict line. So the heading rule would show `unknown` for most gates. Worse, the files live on the issue's branch,
which every brigade role pushes to with the same git identity (`fogondev-agent`), so a file's content says nothing
about who wrote it: the Developer could write `FOGO-94-security.md` with `**approved**`.

Every gate also posts a `fogon: verdict` comment on the issue (D16), with one format (`gate`, `result`, `transition`,
optional `head`), and Multica records who posted it. C7 reads those:

- **Source:** the issue's comments through `IssueThreads::thread` (the human's token, unfolded). No new Multica
  operation and no GitHub call.
- **Counted:** a comment whose header passes `MessageHeader::parse` with `kind: verdict`, **whose `task` equals the
  issue's key** (a verdict copied from another issue does not count; CISO N3), whose `gate` is the
  `status_key` of a gate step of the brigade's workflow template (a step with a `back_status_key`: today
  `design_review`, `integration`, `qa`, `security_review`), **and whose author is an agent** (`AuthorKind::Agent`)
  **whose remote id is an agent of the factory with the role that handles that step** (`TemplateStep.handler`: CISO for
  `design_review` and `security_review`, DevOps for `integration`, QA for `qa`).
- **Where the role comes from (CISO N2):** Fogón's own factory state, the agents of `factory.yaml` with their `role`
  and the `remote_id` that `fogon sync` stored. Never `IssueThreads::agent_role`, which reads the agent's instructions
  in Multica, where they can be edited.
- **`head` (CISO N3):** `MessageHeader` gains an optional `head` field (about 5 lines in `evals::domain::header`); the
  pass keeps it only when it is 7 to 40 lowercase hex characters.
- **Entry per gate:** `verdict` is the newest counted comment's `result` (`approved` or `rejected`, anything else
  `unknown`); `pass` is the number of counted comments for that gate; `head` is the newest one's `head` value when it is
  7 to 40 lowercase hex characters, else `null`; `station` is that author's factory name; `at` its time. Entries are in
  workflow order; a gate with no counted verdict has no entry.
- **How Multica decides the author (the rule and its limits, per the Architect's lesson from FOGO-96).** Observed on
  FOGO-92 and this issue (2026-12-08, `multica issue comment list --output json`): a comment an agent posts with its
  run's task token (`mat_`) has `author_type: agent` and `author_id` = that agent's id (the CISO's verdicts carry the
  CISO's id, the Chief of Staff's handoff carries the Chief of Staff's id). A run's token belongs to one agent, so the
  Developer's run cannot post as the CISO. The CI gate (D76) runs inside the DevOps run with that run's token, so its
  verdicts are authored by the DevOps agent and count for `integration`. Limits, accepted for v1 and stated in the
  contract: (a) a person with access to the workspace can post a header, but a member is never counted; (b) an agent
  can post a verdict for its own gate at any time, not only while the issue is at that step (a CISO's
  `security_review` verdict during design would count); (c) unlike CH1's chat, where an agent's token resolved to the
  runtime owner (FOGO-96), issue comments keep the agent as author; if Multica ever changes that, verdicts by agents
  stop counting and the pass shows no checks (fails closed, never shows a forged one); (d) when Multica truncates the
  thread (`IssueThread.truncated`), a newer rejection may be missing, so every entry's `verdict` is `unknown` and
  `Pass.checks_truncated` is `true` (CISO N1); `pass`, `station` and `at` still describe what was read.
- The comment body after the header is never returned. Only the fields above leave the daemon.

The trade-off: the pass shows the gates' decisions as Multica recorded them, not the review documents. The documents
stay in the PR diff for the human to read.

### 4. The pass has no `memory` member (D63)

FOGO-85 (AC37) listed "pending memory proposals whose `task` is this issue". Since D62 and D63 (2026-12-07) memory is
Brasa: lessons are kept by verified outcomes, not approved by the human, and there are no pending proposals to show.
`Pass.memory` is removed from the contract (in place: no daemon served `getPass`; see the contract's header) and AC37
is withdrawn, the way D60 withdrew AC20b. Showing what Brasa learned from an issue would be a new read model over
`MemoryPort`; it is not in C7. Note for the Chief of Staff: W1 (FOGO-102, memory approve and reject) is affected by D63
the same way.

### 5. Linked pull requests: which ones, and their URL

`listIssuePullRequests` returns every PR Multica linked, by title, branch or by hand, so a linked PR can be in any
repository. The pass (and later W4's merge) acts only on the project's own code:

- A row counts only when `provider` is `github`, `repo_owner` and `repo_name` match `[A-Za-z0-9._-]{1,100}` (and are not
  `.` or `..`), `number` is 1 to 2^53 − 1, and `owner/name` is one of the project's repositories in `factory.yaml` (the
  home repo and the other repos, parsed with the shared `repo_url` rules; compared case-insensitively, as GitHub does).
- **No forks (CISO F1).** A PR from a fork against the project's repository passes the checks above (Multica links it
  by its title). GitHub decides: a PR is shown only when its `pull` read gives `head.repo.full_name` equal to
  `base.repo.full_name`, and both equal the linked `owner/name` (case-insensitive), the rule the CI gate already
  applies (`decide.rs`, `head_repo == base_repo`). A null `head.repo` (deleted fork) fails it. A PR that fails it is
  counted in `prs_ignored`, never shown, never counted in `pr_count` and never shipped. Since only GitHub knows the
  head repository, a linked PR is **confirmed** only once its GitHub facts are read; Multica's list alone never shows,
  counts or ships a PR.
- At most 20 rows are shown, ordered by `repo` then `number`; the rest and every dropped row are counted in
  `prs_ignored`.
- `url` is built as `https://github.com/<owner>/<name>/pull/<number>`; Multica's `html_url` and GitHub's are never read
  or returned.
- `state` comes from GitHub (`merged: true` → `merged`, else `open`/`closed`). Multica's `state` is read only for
  `pr.shipped` and for the refresh rule below.

### 6. CI roll-up (`ci`)

From `check_runs(repo, head_sha)` (the existing paged read, at most 1,000 runs; more is a failed read):

1. Group the runs by `(app_id, name)`; in each group keep the run with the greatest `id` (a re-run replaces its own
   earlier run, but a run from another app with the same name cannot hide it).
2. No runs: `none`. Any kept run `completed` with a failing conclusion (anything but `success`, `neutral`,
   `skipped`, the gate's own classification): `failing`. Else any kept run not `completed`: `pending`. Else `passing`.

Every run counts, required or not: the pass shows the whole CI, and a failing optional check is worth showing. Required
checks stay GitHub's job at merge (W4).

### 7. Review decision (`review_decision`)

From `reviews(repo, number)` (all pages, at most 10): skip reviews whose `user` is null or whose `state` is not
`APPROVED`, `CHANGES_REQUESTED` or `DISMISSED`; per `user.id`, keep the one with the greatest `id`. Then: any kept
`CHANGES_REQUESTED` → `changes_requested`; else any kept `APPROVED` → `approved`; else `null`. A `DISMISSED` review
clears that reviewer. `review_required` is never produced (Decision 1).

### 8. When GitHub is available

The pass and the refresh ask GitHub only through `gh`, run as the human, at the absolute path C8's lookup finds:

- no `gh` found → `github: unavailable`, `github_reason: gh_missing`;
- `gh_status` not signed in → `gh_signed_out`. The answer is cached for 60 s (one `gh auth status` per minute at most,
  shared by the collector and the endpoint);
- any `Forge` read of the request fails → `github_failed`, and the daemon writes one line to stderr naming the
  operation and the PR (`owner/name#number`), never `gh` output. One failed read makes the whole `prs` list empty (no
  partial list that looks complete), and **the request stops at that first failed read** (CISO N4): no further `gh`
  call is made for it.
- **Deadline (CISO N4):** the GitHub part of one pass request (every PR's reads together) has an overall deadline of
  30 s; past it the running `gh` is killed with its group and the answer is `github_failed`. So one request holds its
  slot for at most about 30 s of GitHub time, not 20 PRs × 5 calls × 10 s.
- In every case `checks` is still served (it needs only Multica) and the response is `200`. `GET /v1/setup/check`
  already reports the `gh` facts (C8), which is "says why" of AC38.

### 9. The collector's PR refresh, `pr_count` and `pass.changed`

After the cycle's diff events and the line's tracker, in each successful cycle that is not the baseline:

1. **Multica:** for the first 20 issues of the board's `pass` list (the `ready_for_human` issues, oldest first; the
   FOGO-85 cap of 20 `ready_for_human` issues per cycle, which C7 is the first to apply), read their linked PRs. The
   service's `pass[].pr_count` is the number of **confirmed** PRs (Decision 5: GitHub facts read and same repository),
   served from daemon memory; `0` until they are read.
2. **GitHub budget:** at most **10 PR refreshes per rolling 60 seconds**, each PR at most once per 60 s, least recently
   refreshed first; a refresh is `pull`, `check_runs` of its head and `reviews` (3 to 5 `gh` calls). So the daemon
   makes at most about 50 `gh` calls a minute (3,000 an hour against GitHub's 5,000 for the human), however many issues
   wait at the pass. A PR whose GitHub state is `merged` or `closed` is refreshed again only when Multica's state for
   it changes. Nothing is read from GitHub when `gh` is unavailable (Decision 8); the refresh tries again after the
   60-second cache.
3. **Change detection (core, pure):** per issue, the facts are the set of shown PRs and, per PR, `(state, head_sha,
   ci, review_decision)`. When an issue's facts differ from its previous refresh, append `pass.changed {issue}`. The
   first refresh of an issue (after start, or after it re-enters `ready_for_human`) emits nothing. An issue that leaves
   `ready_for_human` drops its facts, except an issue that moved to `done`: its facts are kept until Decision 10's
   pending check has used them (CISO N6 of design pass 2); without them that check reads `pull`, and the fork check
   always runs before shipping.
4. The endpoint uses a PR's cached GitHub facts when they are at most 60 s old, and refreshes them otherwise (outside
   the collector's budget: the human's reads are bounded by the two slots).

FOGO-85's design review counted "20 PR refreshes per cycle"; this budget is lower and per minute, so a short poll
interval cannot raise it.

### 10. `pr.shipped` (AC38b, moved from C3)

- When the cycle's diff has `issue.status_changed` with `to: done`, the issue joins a pending set. Its linked PRs are
  read from Multica in the same cycle, sharing the 20-reads cap of step 1 of Decision 9 (pending issues first; the
  rest wait for the next cycle).
- Multica's list does not say where a PR's head lives, so the fork check (CISO F1) uses GitHub: for each PR that
  passes Decision 5's Multica checks and has Multica `state: merged`, the collector takes its cached GitHub facts
  (kept while the issue was in `ready_for_human`) or, when it has none, reads `pull` once, counted in the GitHub budget
  (a pending issue waits for the next window when the budget is spent). Only PRs whose `head.repo` equals `base.repo`
  and the linked repository, and whose GitHub state is `merged`, count. When `gh` is unavailable, the issue stays
  pending (at most 10 minutes, then dropped without an event): a PR is never shipped on Multica's word alone.
- If at least one PR counts, append `pr.shipped {issue, prs: [urls of those PRs]}` and remember the issue key in a
  shipped set. An issue already in the set never emits again in this daemon run.
  No merged PR: nothing, and the issue leaves the pending set.
- The shipped set holds at most 4,096 keys (oldest evicted). W4 inserts into the same set before it emits, so a merge
  from the app and the collector's later sight of `done` give one event.
- The baseline cycle emits nothing (it has no status changes), so an issue that reached `done` while the daemon was
  down does not ship on restart.

### 11. `gh` never blocks the daemon

`GhForge` and `gh_status` are blocking (a child process and a polling loop). Every call from `fogon-daemon` runs on a
blocking thread (`tokio::task::spawn_blocking`), never on an async worker. The runner starts `gh` with
`process_group(0)` and, at the deadline, kills the group (`/bin/kill -KILL -<pid>`, then `child.kill()` if that
fails) and reaps the child, as C8 does (C8's CISO N4: on macOS `gh`'s keyring helper may outlive it). In the daemon
the per-call timeout is 10 s (`with_timeout`); the CI gate keeps its 60 s.

## Behavior

`GET /v1/issues/{key}/pass`:

1. Envelope as every route; setup mode → `409 setup_required`.
2. Resolve `key` through the state (the issue's remote id and project; the same store the board reads). Unknown, or a
   project not in the factory → `404 not_found`.
3. Take a pass read slot (2; 10 s wait; else `502 orchestrator_unavailable`).
4. Multica: linked PRs and the comment thread (both required; a failure → `502 orchestrator_unavailable`).
5. GitHub (Decision 8): for each shown PR, its facts (cache or refresh).
6. Answer:

```json
{
  "issue": {"key": "FOGO-94", "title": "fogond C7: the pass", "project": "fogon", "status": "ready_for_human"},
  "github": "available",
  "github_reason": null,
  "prs": [
    {"url": "https://github.com/fogondev/fogon/pull/130", "number": 130, "repo": "fogondev/fogon",
     "title": "feat(daemon): the pass (FOGO-94)", "state": "open",
     "head_sha": "8230cb1e2f0d4c1b9a7e6d5c4b3a2918f7e6d5c4", "review_decision": null, "ci": "passing"}
  ],
  "prs_ignored": 0,
  "checks_truncated": false,
  "checks": [
    {"gate": "design_review", "verdict": "approved", "pass": 1, "head": null, "station": "ciso", "at": "2026-12-08T18:00:00Z"},
    {"gate": "integration", "verdict": "approved", "pass": 2, "head": "8230cb1", "station": "devops", "at": "2026-12-09T10:00:00Z"}
  ]
}
```

## Data model

No migration. In daemon memory only: per `ready_for_human` issue, its shown PRs and their last GitHub facts with the
refresh time; the GitHub budget window; the `gh` availability with its time; the pending and shipped sets (at most
4,096 keys each). All of it is rebuilt after a restart.

## Inputs, trust boundaries and secrets (for the threat model)

- **Inputs:** the path `key` (contract pattern); Multica's linked PRs (provider, owner, name, number, state), issue
  comments (author kind and id, body, time); GitHub's pull (`state`, `merged`, `head.sha`, `title`, plus what the gate
  already reads), check runs, reviews (`id`, `user.id`, `state`); the exit code of `gh auth status`.
- **Boundaries:**
  1. Multica's link data vs. what the daemon acts on: only the project's repositories, and only PRs GitHub confirms
     are not from a fork (head and base repository equal the linked one; CISO F1); URL rebuilt from validated
     parts; owner, name, number validated before `gh` runs (FOGO-144's checks); at most 20.
  2. Agent-written comments vs. "what each station checked": counted only from factory agents with the gate's
     handler role in Fogón's factory state (never Multica's agent instructions; N2), by Multica's author id, never by
     the header's `from:`, and only with `task` equal to the issue key (N3); a truncated thread gives no verdict (N1).
  3. GitHub text vs. the human's screen: PR `title` escaped (`<U+XXXX>`) and cut to 200; check-run and review text is
     never read; check-run names and conclusions are reduced to the four `ci` values.
  4. Upstream load: the GitHub budget (Decision 9), the 20-issue cap, two endpoint slots, a 10 s `gh` deadline.
- **Secrets:** the human's GitHub session stays inside `gh` (clean environment: `HOME`, `PATH`, `GH_PROMPT_DISABLED`,
  `NO_COLOR`; stdout capped and parsed; stderr only searched for `HTTP 404`, never copied). The Multica token as in
  C1. No new secret.

## Acceptance criteria

Each is checked by a test through the crate's public interface: `fogon-core` with fixtures and fakes, adapters
against the emulators or stubs, `fogond` (`crates/fogon-daemon/tests/`) against `fogon-multica-emulator` and the `gh`
stand-in (a `PATH` whose `gh` is the stand-in) on a temporary `HOME`.

- **AC35.** (Daemon) For a `ready_for_human` issue with two linked PRs of the project's home repo seeded in both
  emulators, `GET /v1/issues/{key}/pass` returns both with `url` (built), `repo`, `title`, `state`, `head_sha`,
  `review_decision` and `ci` from the stand-in, ordered by `repo` and `number`; after a collector cycle,
  `GET /v1/service` shows `pr_count: 2` for it.
- **AC35a.** (Core) CI roll-up: no runs → `none`; one `in_progress` and one `success` → `pending`; one `failure` and one
  `in_progress` → `failing`; `success`, `neutral`, `skipped` → `passing`; a `failure` re-run by the same app with a
  greater id and `success` → `passing`; a `failure` followed by a same-name `success` from another app with a greater
  id → `failing`.
- **AC35b.** (Core) Review decision: no reviews → `null`; `COMMENTED` only → `null`; reviewer A `APPROVED` →
  `approved`; A `APPROVED` then B `CHANGES_REQUESTED` → `changes_requested`; A `CHANGES_REQUESTED` then A `APPROVED`
  → `approved`; A `APPROVED` then A `DISMISSED` → `null`; a review with `user: null` is skipped.
- **AC35c.** (Daemon) Linked-PR filter: with Multica rows for a `gitlab` provider, a repository outside the project, an
  owner `../x`, a PR of the home repo whose stand-in `head.repo` is a fork (`attacker/<repo>`), one whose `head.repo`
  is null, and 22 PRs of the home repo whose `html_url` points to `https://evil.example/...`, the pass shows 20 PRs,
  `prs_ignored` is 7, every `url` starts with `https://github.com/<owner>/<repo>/pull/`, and neither `evil.example`
  nor the foreign repository appears in the response or in the stand-in's recorded calls. (CISO F1) For an issue
  whose only linked PR is the fork's, `GET /v1/service` shows `pr_count: 0` after a cycle, and moving the issue to
  `done` with that PR seeded `merged` in both emulators emits no `pr.shipped`.
- **AC35d.** (Daemon) `pass.changed`: after the first refresh of a `ready_for_human` issue (no event), changing a PR's
  check run in the stand-in's state from `in_progress` to `failure` emits exactly one `pass.changed {issue}` within two
  poll intervals once the 60 s refresh window has passed (the test shortens the window and the budget through the
  test-only configuration C5 uses for its slot wait, never in a release build); an unchanged second refresh emits none.
- **AC35e.** (Daemon) Budget: with 15 open PRs across `ready_for_human` issues and the shortest poll interval, the
  stand-in records at most 10 `pulls/{n}` calls in any 60 s window and no PR twice within 60 s (with the test window
  scaled as in AC35d).
- **AC35f.** (Adapter, `fogon-github`) Against the stand-in: `reviews` reads every page until a page has fewer than
  100, and 11 full pages is `ForgeError`; `pull` returns `title`; a stub `gh` that starts `sleep 30` in the background
  and then sleeps is killed at the deadline with its process group (neither process is alive afterwards, and the stub
  is reaped); the existing 1.0.0 operations' tests still pass unchanged.
- **AC35g.** (Adapter, `fogon-multica`) Against the emulator: `listIssuePullRequests` returns the seeded rows' five
  fields; a row with another provider or an invalid owner, name or number is dropped and counted; an unseeded issue
  is not found; a body over 1 MiB is an error.
- **AC36.** (Core, then daemon) Checks: from a fixture thread, a `design_review` verdict by the CISO agent, two
  `integration` verdicts by the DevOps agent (the newer `approved` with `head: 8230cb1`) and a `qa` verdict by the QA
  agent give three entries in workflow order with `pass` 1, 2 and 1, the newest `verdict`, `head` `8230cb1` for
  integration, `station` and `at`. Not counted: a `security_review` verdict by the Developer agent, one by a member,
  one by an agent outside the factory, a CISO verdict with `gate: integration`, a verdict with `gate: in_dev`, a header
  the strict reader refuses, (N3) a CISO `approved` verdict whose `task` is another issue's key, and (N2) a verdict by
  an agent whose Multica instructions name the role `ciso` but whose role in the factory state is `developer`. A
  `result: blocked` gives `verdict: unknown`; a `head: XYZ` gives `head: null`. (N1) The same thread marked truncated
  gives `checks_truncated: true` and every `verdict: unknown`. No comment text other than these fields is in the
  response. The daemon test gets the same entries from the emulator's seeded comments.
- **AC37.** Withdrawn by D63 (Decision 4). The contract's `Pass` has no `memory` member.
- **AC38.** (Daemon) With no `gh` in `PATH`: `github: unavailable`, `github_reason: gh_missing`, `prs: []`, `checks`
  still filled, status `200`. With a stand-in whose `auth status` exits 1: `gh_signed_out`. With a stand-in that fails
  `pulls/{n}` (exit 1, stderr holding a fake `ghp_` token): `github_failed`, `prs: []`, and the token appears in no
  response, event or daemon output line. `gh auth status` runs at most once per 60 s across the endpoint and the
  collector (stand-in call count, window scaled).
- **AC38b.** (Daemon) `pr.shipped`: an issue moved to `done` through `POST /_emulator/issues/{id}/status` with one
  linked PR seeded `merged` emits exactly one `pr.shipped {issue, prs: [url]}` after the next cycle; moving it back to
  `in_dev` and to `done` again emits nothing more; an issue reaching `done` with only an `open` or `closed` PR, or
  with only a foreign-repository PR, emits nothing; the baseline cycle emits nothing.
- **AC38c.** (Daemon) No blocking: while two pass requests wait on a stand-in `gh` that sleeps 5 s, a third pass
  request answers `502 orchestrator_unavailable` after the slot wait (scaled), and `GET /v1/health` answers within
  1 s. (CISO N4) With five linked PRs and a stand-in whose first `pulls/{n}` call fails, the stand-in records no
  other call for that request; with a stand-in where every call takes 4 s, the request answers `github_failed` after
  the 30 s GitHub deadline (scaled in the test), and no `gh` process of it is alive afterwards.
- **AC38d.** (Contract) `fogond.yaml`'s `Pass` and `PullRequest` validate the daemon's responses in AC35 and AC38
  (the existing contract test, extended), and `info.version` equals the daemon's `CONTRACT_VERSION`.

## Testing

- **Unit (`fogon-core`, `pass` context):** CI roll-up, review decision, verdict selection with the workflow template
  and a factory roster, linked-PR filter and URL builder, change detection. Fixtures only.
- **Adapters:** `fogon-github` reviews, title, process group (stand-in and shell stubs); `fogon-multica` linked PRs
  (emulator).
- **Binary:** `fogond` with both emulators; SSE read with a timeout for `pass.changed` and `pr.shipped`.
- **Emulators (dev tools, not counted):** the Multica emulator's `pull_requests` seed; the `gh` stand-in's `title`,
  `reviews` (paged), `auth status`, a state that a test can change between cycles, and a record of calls.
- **QA:** server criteria without a UI; QA marks them `PASS (CI)` naming these tests, as for C5.
- **Coverage:** at least 80% of lines (`make check`).

## Size estimate

Production lines only (tests, contracts, emulators and stand-ins not counted):

| Piece | Lines |
| --- | --- |
| `fogon-core` `pass`: CI roll-up 30, review decision 30, verdict selection over the template and roster 60, linked-PR filter and URL 35, change detection 30 | 185 |
| `Forge::reviews`, `Review`, `Pull.title` in core | 15 |
| `fogon-github`: reviews with paging 45, title 5, process group and group kill 20 | 70 |
| `fogon-multica`: linked PRs read with row checks | 50 |
| `fogon-host-runtime`: `CliProbe::gh_path` | 5 |
| `fogon-daemon`: availability with the 60 s cache 35, pass endpoint with slots and blocking calls 100, collector refresh with the budget, `pr_count` and `pass.changed` 90, `pr.shipped` with pending and shipped sets 40 | 265 |
| CISO design pass 1: fork check in the core filter (F1) 15, `pr.shipped` confirmation through GitHub with the pending timeout (F1) 25, truncated thread (N1) 5, `MessageHeader.head` and the `task` check (N3) 10, stop at the first failure and the 30 s deadline (N4) 15 | 70 |
| **Total** | **about 660** |

FOGO-85 estimated 480. The difference: the verdict source moved from a file parser (50) to the authenticated
selection (60) and the GitHub `contents` read is gone (−40), but the linked-PR filter (35), the review decision (30),
the GitHub budget and availability cache (about 45), the process group (20) and the design review's findings (70) were
not in the first estimate. Above
the 400 target, under the 800 guideline. Kept as one part: the PR facts, the view that shows them and the events about
them are one behavior; `checks` alone (about 70 lines) is too small to stand as its own PR and shares the endpoint.

## Notes for later parts

- **W4 (merge, FOGO-105):** compares the request's `prs` with the shown PRs of Decision 5 (same filter, same 20 cap),
  re-reads each PR's `pull` right before merging and refuses (`409 conflict`) one whose `head.repo` is not its
  `base.repo` and the linked repository (CISO F1: a fork is never merged from the pass), merges through a new `Forge`
  write, and inserts into the shipped set before emitting `pr.shipped`.
- **G2 (REST backend, FOGO-101):** implements `Forge` (including `reviews`) over `reqwest` on the same `github.yaml`
  paths; availability then also depends on `github_method` (G1).
- **W1 (memory review, FOGO-102):** D63 removed human approval of memory; the Chief of Staff should confirm with the
  human whether W1 is still wanted before it is designed.
- **Verdict files:** if the gate roles ever write one fixed verdict line in their review files, the pass could link
  to them; that is a change to `roles/` (the human's), not to C7.
