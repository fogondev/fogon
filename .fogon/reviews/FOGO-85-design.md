# FOGO-85 design review (CISO)

## Pass 4: head `e2ad413` (PR #66, spec revision 7): **approved**

Reviewed `git diff a3ae754 e2ad413`: spec and contract only, ADR 0015 untouched. I checked the fix for F1 of
security review pass 2, and checked each sub-issue's description.

| Finding | Where it is now | Verdict |
| --- | --- | --- |
| N7: version suffixes, missing runners, unknown programs | AC59c and AC63b. A trailing version (`-?[0-9][0-9.]*$`) is removed before matching. `uv`, `uvx`, `pipx`, `pip`, `poetry`, `openssl`, `dig` and `nslookup` are on `HARD_DENY`. An exact-name `KNOWN_SAFE` list of read-only tools gets no warning; everything else gets `runs_code: true` (`unknown_program` / `project_runner`). FOGO-98, and FOGO-99 for the install re-check. | fixed |
| N8: workflow-changing multica words | AC59c, with `affects_workflow` in the contract's `ApprovalCard` (required). FOGO-98. | fixed |
| N9: `scrub` on `failure` | AC53b, with a fixture-secret case (Multica token, `ghp_`, `-----BEGIN`) checked in responses and events. CH1 now has a CISO design check before code. FOGO-96. | fixed |
| N10: per-cycle cap and text cache | AC58e: 20 issues per cycle, oldest first, tested with 45 issues (20/20/5); an LRU cache of 500 entries, so each comment is read upstream once. FOGO-112. | fixed |
| N11: CoS chat wakeups | Andrew's change to the CoS role (D46), relayed by the Chief of Staff. | open, non-blocking, not the brigade's |

Version stripping only maps a name onto a list entry. That can deny more, never allow more:
- `KNOWN_SAFE` matches the exact name, so `cat2` is an unknown program.
- The only list entry that ends in a digit is `python3`, and it is still denied through `python`.

No new findings. Nothing else changed since pass 3.

The issue goes through `security_review` again. There I will check that the spec at the PR's head still holds
AC59c, AC53b and AC58e, and that the sub-issues still name them.

## Pass 3: head `5db63cb` (`fogon/FOGO-85-native-chat`, PR #66): **approved**

Reviewed the D60/D61 amendment: spec revision 6 ("Chat with the Chief of Staff", "Inputs, trust boundaries and
secrets", CH1, CH2 and CH4 ACs), ADR 0015 Decisions 7 and 10, and the contract's chat schemas. It adds no new
dependency.

### Threat model of the change

| Threat | Control | Verdict |
| --- | --- | --- |
| A role other than the CoS talks to the human (D15) | `chief_of_staff` only from the session's agent or a comment by the CoS **agent id**. A `to: [human]` header from any other author never enters the thread. `other` gets no card and no chips (AC53, AC58d). | ok |
| Agent-made text on the human's screen | Card strings, `quick_actions` (≤ 6, 1–80 characters) and `failure` (≤ 300) are escaped, limited and `x-fogon-untrusted`. Cards use the same parser for both sources, and `order_up`/`approval` from an agent is a `card_error` (AC51). | ok (N9) |
| A chip used as a command | Tapping a chip only sends its visible label as the human's own text, after fogond's header. It is never a fogond action. | ok |
| Header spoofing in human messages | fogond writes the header; the request's text stays body text (AC57). | ok |
| A reply aimed at the wrong issue | `in_reply_to` must be a message of this project's thread that holds a card (AC56b). The target issue and comment thread come from the stored reference, never from the request (AC58f). | ok |
| Double send | `Idempotency-Key` maps to Multica's `submission_id`, so a retry is deduplicated on both sides (AC58). | ok |
| Answers given by someone else | "Answered" comes from fogond's `chat_answers`, or from a later message by the token's user with `reply_to`. | ok |
| Flooding Multica | Fast polling (2 s) only while a session is `thinking` or for 60 s after a send. CH4 reads only issues whose `updated_at` moved, from a stored anchor (AC58e). | ok (N10) |
| Secrets | The Multica token is used only inside `fogon-multica`. Note text is not stored, only references. | ok (N9) |

### Non-blocking findings

- **N9 (CH1). Scrub `failure`.** `failure_reason` comes from Multica's runtime, not from the CoS. It can carry a
  provider error or stderr text with tokens or paths. Before escaping and cutting it, run it through the same `scrub`
  as the line (C5). Add a case to AC53b: a fixture secret in `failure_reason` never appears.
- **N10 (CH4). Bound the reads per cycle.**
  - The number of moved issues read per cycle has no limit. Cap it as C2 caps runs (for example 20, oldest first).
  - Showing a page of `issue` notes reads each comment's text from Multica. Cache the text per comment id (bounded,
    in memory) so paging does not repeat upstream calls.
- **N11 (FOGO-109, for Andrew, D46).** The CoS role gets `chat wakeup *`. A wakeup can start new CoS turns with no
  human message, which costs tokens. The role change should cap the active wakeups per session (for example one per
  issue) and use only `--until-issue` conditions. This is a role change for the human, not for the brigade.

### Scanners

Not applicable at design review.

## Pass 2: head `f741e27`: **approved**

Reviewed the changes since pass 1 (spec revision 5, ADR 0015 Decision 8, contract) against the pass 1 findings and
the guard (`crates/fogon-claude-code/src/guard/bash.rs`).

### Pass 1 findings

- **F1: fixed.** A card now needs all three checks:
  - the whole error result of a `Bash` call equals the guard line, anchored at both ends, with the station's own guard
    command, policy path and role;
  - the subject is a command word of the same call;
  - the guard's evaluator refuses that command again under the station's policy.

  The third check makes the detection sound on its own. If the evaluator refuses the command, the hook refused it
  too, so the command never ran and could not have printed a fake line. AC60b covers every forgery case from pass 1.
  ADR 0015 Decision 8 no longer claims that agents cannot forge cards.
- **F2: fixed.**
  - One shared source in `fogon-core`: the guard's lists move there unchanged, and its tests must pass unchanged.
  - `HARD_DENY` now covers code runners, network tools and machine tools.
  - Multica words must be on an allow-list.
  - `runs_code` comes with a warning.
  - `fogon permissions install` re-checks the `allow` entries and refuses the whole install on a bad one.
  - Tested by AC59, AC63 and AC63b.
- **N1–N6: fixed.**
  - N1: the `origin` URL is stripped of credentials (AC40, contract `home_repo`).
  - N2: an `order_up` or `approval` card in a comment gets `card_error` (AC51).
  - N3: new section "Requirements for the desktop app issue".
  - N4: the path rule now covers absolute paths and paths outside the work directory (AC29).
  - N5: the Tauri side checks the process (`pid`, owner, `exe`, start time) before sending a secret (AC49b). I accept
    the reasoning against an HMAC challenge: a same-user process can read the file anyway.
  - N6: the token is stored under `dev.fogon.github`, bound to the host that issued it, and never sent to another host
    (AC66b).

### New non-blocking findings (carry into AP1's CISO design check)

- **N7 (AP1). A deny-list never ends.**
  - The program pattern `[a-z0-9][a-z0-9._+-]{0,31}` accepts versioned interpreter names. `python3.12`, `node22`,
    `perl5.34` and `ruby3.3` are not in `INTERPRETERS` or `HARD_DENY`. The guard refuses them only as "not allowed",
    so they would be allowable, and each one equals a shell.
  - Other code runners and network tools are missing too: `uv`, `uvx`, `pipx`, `pip`, `poetry`, `openssl`
    (`s_client`), `dig`, `nslookup`.
  - Expected:
    - Normalize a trailing version (`[0-9][0-9.]*$`) before matching the lists, and test it.
    - Add the tools above.
    - Mark any program that is not on a small known-safe list with `runs_code: true`, with an "unknown program, may
      run code" warning. The safe default then no longer depends on the deny-list being complete.
- **N8 (AP1). Some allowed multica words affect the workflow.** `issue status`, `issue assign`, `issue metadata set`
  and `issue update` are on the multica allow-list. They let a station move issues between gates or reset
  `fogon_rejects_*`. The human decides, so this does not block. The card should show a warning for these words,
  like `runs_code`, for example `affects_workflow: true`.

### Scanners

Not applicable at design review.

## Pass 1: head `2409ff1`: **rejected**

Reviewed: `.fogon/specs/FOGO-85.md` (revision 4), `.fogon/adr/0015-fogond-local-api.md` (accepted), `.fogon/contracts/fogond.yaml`
(1.0.0), against D26, D32, D41, D42, D46, D47, D48, D57–D59 and the guard in `crates/fogon-claude-code/src/guard/`.
ADR number 0015 is free on `develop` and on every branch.

### Threat model

| Asset | Threat | Control in the design | Verdict |
| --- | --- | --- | --- |
| API token (the human's session) | Another local user reads it | `~/.fogon` `0700` owned by the user, `fogond.json` `0600`, new token every start, agents run as another user (D32) | ok |
| API | Browser page, CSRF, DNS rebinding | Exact `Host` allow-list, `Origin` allow-list (Tauri origins + `--allow-origin`), bearer token in a header (never a cookie, never in the query), JSON-only writes force a preflight, no `*`, no credentials | ok |
| API | Brute force, timing | 256-bit token, constant-time compare | ok |
| Multica token, GitHub token | Leak in a response, event or log | Keychain only; received once in W5 and never echoed or logged; device code kept in memory; no client secret; AC14, AC49, AC64 | ok |
| Secrets agents read | Leak through "the line" | Never forwards tool I/O: fixed templates, allow-listed fields, path deny-list, `scrub`, cut to 120, property test (AC29–AC31) | ok (N4) |
| Human's screen | Agent-written text (titles, chat, cards, memory, verdicts) | Escaped hidden characters, length limits, cards validated against a schema, `x-fogon-untrusted` + "raw HTML disabled" in the contract, CoS identified by agent id and never by the header | ok (N2, N3) |
| Human writes | Acting on stale state, double action, admin bypass | `expected_status`, merge only at the SHAs the human saw, `--match-head-commit`, never `--admin`, `Idempotency-Key`, a lock per target, a CISO design check per write | ok |
| Agents' permissions | "Always allow" widens a policy | Rule derived by fogond, hard-deny list, structural refusals not allowable, `factory.yaml` backup, reinstall is a separate human `sudo` step | **F1, F2** |
| Upstream (Multica, GitHub) | Flooding, abuse | At most 20 runs and 20 PR refreshes per cycle, poll interval 5–600 s, device-flow `interval`/`slow_down` respected | ok |
| Daemon memory | A slow SSE client | 256-event queue per client, then `resync`; 1,024-event ring | ok |
| Local filesystem | Path traversal through inspect, bring a project, memory id | Absolute, canonical path under `$HOME`, no symlink at any level; UUID v7 before any memory path | ok (N1) |

The core envelope (C1–C3) is sound and ready to build. The blocking findings are only in the approval cards (AP1, AP2).

### Blocking findings

**F1. A refusal can be spoofed, so a fogond-signed approval card can be forged.** Spec "Approval cards", Detection
(lines 289–306); ADR 0015, Decision 8 ("an agent cannot forge one").
- Detection is "a tool result marked as an error whose text **contains** `fogon policy (<role>): <reason>`". Any
  failed tool call whose output holds that string matches. Examples: `grep` over the guard's own tests (this review
  produced that output), a failing `cat` of a file or an issue comment that someone else wrote, or a prompt-injected
  agent that prints the line and exits 1.
- fogond then shows a card **authored by `fogond`**, the one author the human is told to trust. It offers "Always
  allow" for a program that the guard never refused and that the attacker chose.
- The ADR's claim is wrong: the agent cannot write the card, but it controls the text the card is built from.
- AP1 is a read, so it gets no CISO design check before code. The fix has to be in this design.
- **Expected fix:**
  - A refusal matches only the guard hook's exact form, anchored at the start of the tool result: Claude Code's
    `PreToolUse:<tool> hook error: [<guard command>]: fogon policy (<role>): <reason>`, with the guard command
    matching the installed guard path.
  - `<role>` must equal the run's station role.
  - The `subject` must equal the program, or the multica words, that fogon-core parses from that **same tool call's**
    `command` input (the first words of a segment). No match means no card.
  - Add these cases to AC59 or AC60: a failed `grep` whose output holds the refusal text; a matching line in the
    middle of a result; a wrong role; a subject that differs from the command. Each gives no card.
  - Correct ADR 0015, Decision 8.

**F2. The hard-deny list does not cover programs that run arbitrary code or multica commands that escalate.**
Spec "Approval cards", the hard-deny list and the `multica` row (lines 292–300); "Always allow" step 4.
- The guard already blocks wrappers (`timeout`, `nohup`, `xargs`, `env`, …) as structural refusals. Good.
- Other code runners, however, go through the allow-list check, so they are `allowable`. Examples: `awk`, `gawk`,
  `lua`, `php`, `tclsh`, `expect`, `deno`, `bun`, `npx`, `open`, `docker`.
  - "Always allow awk" equals "Always allow a shell" (`awk 'BEGIN{system("…")}'`).
  - The card shows only the program name, so the human cannot see that.
- Any multica path of 1–3 words is allowable. That includes subcommands that let one station take over others or
  read credentials: `agent update`, `auth …`, `login`, `config …`, `daemon …`, `workspace …`, `member …`, `runtime …`,
  `squad …`, `autopilot …`, `skill …`. That breaks the role separation the guard enforces (FOGO-79).
- `fogon permissions install` reads `agents[].allow` from `factory.yaml`, which the human can also edit by hand. The
  install does not say it re-checks the list.
- **Expected fix:**
  - The fogon-core hard-deny list also covers general interpreters and code runners that the guard does not treat as
    structural (at least the programs above). The guard's `INTERPRETERS` and `FORBIDDEN_COMMANDS` are referenced from
    one shared source, so the two lists cannot drift.
  - Add a multica hard-deny list by first word: `agent`, `auth`, `login`, `config`, `daemon`, `workspace`, `member`,
    `runtime`, `squad`, `autopilot`, `skill`.
  - Programs known to run project code (`cargo`, `make`, `npm`, `pnpm`, `yarn`, `pip`, …) stay allowable. The card
    marks them `runs_code: true` with a one-line warning.
  - `fogon permissions install` rejects (exits 1) an `allow` entry that hits either hard-deny list, so a hand edit
    cannot widen it.
  - Add these cases to AC59 and AC63.

### Non-blocking findings (carry into the named part's sub-issue as an AC)

- **N1 (C8, W6).** The `origin` remote URL can hold credentials (`https://user:token@github.com/...`). Strip the
  userinfo (and any query) before returning it, and add the case to AC40.
- **N2 (CH1).** A CoS comment whose card `type` is `order_up` or `approval` gets `card_error`. Only fogond produces
  those types, and `author: fogond` is never derived from a comment. Add the case to AC51.
- **N3 (the desktop app).** The contract says "markdown with raw HTML disabled". The app issue must also require:
  - links limited to `https:` (no `javascript:`, `file:`, `data:`, or `tauri:`);
  - no remote images, or images through an allow-list;
  - a strict Tauri CSP.

  An XSS in the webview holds the bearer token, and with it merge and "Always allow".
- **N4 (C5).** State that an absolute path, or a path outside the run's work directory, becomes `a file`. Today the
  rule says "relative to the work directory" but not what happens to the rest.
- **N5 (W5).** The accepted stale-file residual risk is bigger for W5, because the app sends the **Multica token**
  in the body to whatever listens on the port. Before sending any secret, the app checks that the daemon is the real
  one: its `pid` is alive and owned by the user (a Tauri desktop API), or a challenge on `health` that answers an
  HMAC of a nonce with the token. Decide this in W5's design check.
- **N6 (G1).** Scope `repo` gives write access to every repository of the human. Accepted for merge in v1. Note the
  narrower option (a GitHub App with per-repo installs) for later. The keychain entry uses a Fogón-specific service
  name, and the token is used only against the host it was issued for, even if `github.api_url` changes later.

### Points confirmed for Andrew

- "Always allow" takes effect only after the human runs `sudo -u <agents' user> -H fogon permissions install`. That
  keeps a second, explicit human step before any policy changes. From a security view it is the right reading of
  "from the next run". A privileged helper for an automatic reinstall would need its own ADR and review.
- Using the one-time WebSocket ticket from a `POST`, rather than the token in `Sec-WebSocket-Protocol`, is approved.

### Scanners

Not applicable at design review; the `security` workflow runs on the implementation pull requests.
