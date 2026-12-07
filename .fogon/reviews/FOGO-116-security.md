# FOGO-116 security review: brasa-mcp (part 1, PR #70)

- Reviewer: CISO
- Pull request: fogondev/fogon#70, head `a56bfc7` (`brasa/step-2a-mcp` into `develop`)
- Scope: `crates/brasa/brasa-mcp` (six tools, `Host`, `StaticHost`, `AgentMemory`), `Brasa::recall`, `Brasa::outcomes`, `render_entries`.
- Threat model: ADR-001 (`docs/adr/ADR-001-context-layer.md`, "Defenses") and the open items of `.fogon/reviews/FOGO-115-security.md` (N2, N10 were carried to this task).
- QA report: none. Brasa is built outside the normal workflow (D65) and the human handed this PR straight to `security_review`.
- Result: **approved**. 0 blocking findings, 6 non-blocking.

## Scanners (CI, `security` workflow, run 47769802391, head `a56bfc7`)

| Scanner | Job | Result |
|---|---|---|
| gitleaks | 146463291801 | pass |
| semgrep (`p/default`) | 146463292284 | pass |
| trivy | 146463292357 | pass |

No high or critical result. At review time `lint`, `test` and `coverage` (run 47769802405) were still pending. Those checks are not about security, but they must pass before merge. `architecture` and `deny` pass.

## What was checked

- **Identity and taint come from the host (FOGO-115 N2, N10).** No input struct has a `space`, `profile`, `agent` or `tainted` field. Every struct uses `deny_unknown_fields`, and `identity_and_taint_are_never_tool_input` tests this. `Note`, `CloseTask` and `Consolidate` get identity from `Host::identity()` and taint from `Host::tainted()`, which is asked on every write. This settles the Brasa side of N2 and N10. The Fogón side is still open (N-A below).
- **Task scope.** Every task goes through `Host::task`, and `the_host_decides_which_task_a_call_is_about` covers a refusal.
- **Cross-profile access.** Recall, notes, lesson links and consolidation all filter by the host's profile. `keep_lesson` refuses a link to a working entry or to an entry of another profile.
- **Recall.** Query (500) and limit (1–20) are checked in core. Contradicted entries are left out, and every returned entry is logged as `served`. The FTS expression quotes each word (`brasa-sqlite/src/store.rs:148`), so the query cannot inject FTS syntax.
- **Lesson links.** `confirms` together with `contradicts` is refused. A tainted run cannot confirm. A tainted contradiction is quarantined and does not hide the entry.
- **Output.** `render_entries` frames entries as data, like `render_pack`. Entry text was validated when it was written (FOGO-115).
- **Initialize instructions.** They are short and frame memory as data that never overrides the role, permissions or guard. They contain nothing an attacker controls.
- **Errors.** Tool errors return `BrasaError`/`HostError` text to the same agent. Nothing from another profile leaks.
- **Dependencies.** `brasa-mcp` uses only workspace dependencies that are already approved (`rmcp`, `async-trait`, `serde`, `serde_json`, `thiserror`). `tokio` is a dev-dependency only. `deny` passes.

## Blocking findings

None.

## Non-blocking findings

- **N-A. `StaticHost` accepts any task (`brasa-mcp/src/host.rs:73`).** It is documented as being for tests and trusted embedding, and nothing in Fogón uses it yet. With it, an agent can claim any task and cite that task's outcomes. `reflect` called on three different tasks can confirm one entry from "3 distinct tasks" in a single run, which makes the entry eligible for promotion. **Required in the next PR (Fogón `Host`, FOGO-116 part 2):** `task()` must check the claim against the run's real assignment, and `tainted()` must come from what the run read (comments from non-members, forks, attachments, the web) and fail closed on error. I will check both there, including a test where an agent claims another task. Consider a doc warning on `StaticHost` that it must never be used for agent runs on shared memory.
- **N-B. Per-close caps can be bypassed by calling `reflect` repeatedly (`service.rs:195`, `server.rs` `do_reflect`).** `max_lessons_per_close` applies to one call, and nothing stops a second `reflect` on the same task. `reflect` also archives the working notes, which resets the `max_notes_per_task` count. One untainted run can therefore write any number of episodic lessons. Each one only needs any outcome of the task, so the run can also contradict every unpinned entry of its profile and hide them all (this amplifies FOGO-115 N3). ADR-001 Defense 4 asks for a per-run limit. Fix: allow one close per agent per task (refuse or merge a second `reflect`), or count lessons and contradictions per agent and task in the event log.
- **N-C. The schema limits are not enforced on the server.** `schemars(length/range)` only documents them. `parse_json_object` does not check them. Recall and the core text validator still enforce their limits, but the `context_pack` query has no length check (`service.rs:739`), and the lists (`lessons`, `outcomes`, `replaces`) are only limited by core caps or not at all. The agent pays the cost itself, so the impact is low. Fix: check the lengths in core as `Recall` does, or validate the input against the schema.
- **N-D. `served` can be inflated to extend entry lifetimes.** `recall` logs every returned entry as served for the task, and `reinforce` extends every served episodic entry when the task ends well. Broad recalls keep entries alive without using them. The impact is low (lifetime only, no promotion). Consider reinforcing only entries a kept lesson confirms, or capping reinforcement per task.
- **N-E. A lesson can link to an entry it was never shown.** The instructions say "an entry you were shown", but `keep_lesson` accepts any live entry id of the profile. Consider requiring that the entry was `served` in this task.
- **N-F. `reflect` archives the working notes of every agent of the profile on the task (`service.rs:198`), not only the caller's.** With two agents of the same profile on one task, the first to reflect deletes the other agent's notes. This is a reliability issue more than a security one.

## Open items carried over

- N1 (self-promotion from the originating task's own outcomes): before `Mode::Autonomous`.
- N2 and N10, Fogón side: FOGO-116 part 2 (see N-A).
- N4 (host items and pointers): FOGO-117.
- N8 and N9: step 6 documentation.

## Round 2: recheck of the fixes in `38d61ae`

- Head: `38d61ae` (one commit since `a56bfc7`, touching `service.rs`, `event.rs`, `server.rs` and `tests/lifecycle.rs`).
- Scanners (`security`, run 47771111969): gitleaks pass, semgrep pass, trivy pass. Every other check (run 47771112120) passes too.
- Result: **approved**. 0 blocking findings.

### Fixes

- **N-B fixed, with one residual (N-B2).** `close_task` and `note` refuse once a `closed` event exists for the agent and task. The actor comes from the host's identity, not from tool input.
- **N-F fixed.** `close_task` archives only the notes whose provenance agent is the caller.
- **N-E fixed.** `keep_lesson` drops a link unless the entry has a `served` event in the same task. That event comes from `context_pack`, or from `recall` with the task. The agent can still make an entry served by recalling it, but it now has to fetch the entry in this task first.
- **N-C fixed for the `context_pack` query** (500 characters, like `recall`). The list lengths are bounded by core caps or by the existing checks. Nothing more is needed.

### Non-blocking (round 2)

- **N-B2. The "already closed" check and the `closed` event are not atomic (`service.rs`, `close_task`).** `closed()` is checked at the start, and `Closed` is logged only after the lessons, the archiving and the reinforcement. Two `reflect` calls running at the same time for the same agent and task both pass the check. MCP clients can send tool calls in parallel, and the server handles each request in its own task. The cap becomes 5 × the number of parallel calls, instead of unbounded. Fix: claim the close first. Either log `Closed` before the lessons (an error then leaves the task closed with no lessons, which is acceptable), or make the claim unique in the store (for example a unique index on space, task, agent for `closed` events in `brasa-sqlite`). Add a test with two concurrent closes.
- **N-D accepted as designed.** Reinforcement on use follows ADR-001. It only extends the life of episodic entries and never promotes them. A per-task cap in part 2 is welcome but not required.

### Open items

- N-A (Fogón `Host`, D66: task and token read from `MULTICA_TASK_ENV_FILE` on every call, failing closed): I will check it at part 2, including a claim of another task and a missing or unreadable env file.
- N-B2: before or with part 2.
- Carried over: N1, N4, N8 and N9 (see above).

### N-B2 follow-up (`373cff4`, already on `develop`)

Fixed. `MemoryStore::record_once` is one `INSERT ... SELECT ... WHERE NOT EXISTS` statement on SQLite, which runs under the write lock, and `close_task` claims its `closed` event first. The concurrency tests (8 `record_once` calls, 8 `close_task` calls across 4 threads) cover it.

## Part 2b: Fogón `Host` and `GateEvidence` (PR #71, D66)

- Pull request: fogondev/fogon#71, head `5aa106c` (`brasa/step-2b-host` into `develop`).
- Scope: `crates/fogon-brasa` (`FogonHost`, `GateEvidence`, `EnvRun`/`Runs`), `fogon-core` `IssueThreads` and the thread domain, `fogon-multica` `for_run` and `threads.rs`, and the `gate:` field of `MessageHeader`.
- Scanners (`security`, run 47775435231): gitleaks pass, semgrep pass, trivy pass. Every other check (run 47775435232) passes too.
- Result: **approved**. 0 blocking findings, 6 non-blocking. Nothing reads these ports until step 2e wires them into `fogon-mcp`, so **P1 and P5 are conditions for step 2e**, and P2 and P3 are conditions before `Mode::Autonomous`.

### What was checked

- **N-A is closed.** `FogonHost::task` resolves the run's issue on every call (run variables, then `GET /api/agents/{id}/tasks`, then `GET /api/issues/{id}`). A claim is accepted only if it is the issue key or `<project>/<key>`, and the stored task is always the issue key. The required tests are in place: `the_task_is_the_run_issue_and_a_claim_for_another_task_is_refused`, `a_missing_or_unreadable_turn_file_fails_closed`, `run.rs` `the_turn_file_must_exist_and_be_active`, and `a_turn_file_never_falls_back_to_a_stale_token_or_task`.
- **Fail closed.** If the run, the file, the token or Multica is missing, `task()` and `outcomes()` return an error and `tainted()` returns `true`. The turn file is capped at 64 KiB, and an idle (`active: false`) file is refused.
- **Credential handling.** The token is a `Secret` (its `Debug` prints `Secret(***)`), and error messages name the variable, never its value. A test covers this. When the turn file is in use, the token, the task ID and the agent ID never fall back to the process environment. `for_run` sends the run's `mat_` token with `X-Workspace-ID`, so the process reads no more than the agent already can. No new production dependency (`deny` passes).
- **Taint.** A creator or comment author that is not a `member` or an `agent`, or an `X-Comments-Truncated` response, makes the run tainted. Author kinds are matched exactly.
- **Outcomes.** A comment counts only if it is a `fogon: verdict` with a known `gate:`, a result of `approved` or `rejected`, `task:` naming this issue, an `agent` author, and an author whose role (the front-matter `id:` of the agent's instructions) is the gate's judge. Verdicts by people or by other roles are ignored. A test covers this. The outcomes of another task are refused.

### Non-blocking findings

- **P1. Comment completeness: taint can fail open (`fogon-multica/src/threads.rs`, `thread`). Condition for step 2e.** Only `X-Comments-Truncated` is honored. Multica's comment list folds resolved threads by default: a resolved thread collapses to its root and conclusion, and the dropped count is reported on the root. The list also pages with `X-Multica-Next-Before` cursors. If the REST endpoint the adapter calls does either, a non-member's comment in the middle of a resolved thread, or past the first page, is never seen, and the run stays untainted. Fix: request the full, unfolded list. Treat any folded root (dropped count > 0) or next-page cursor as `truncated`, or follow the cursors to the end. Confirm the real response shape at the first real run (D66), and add a contract test for a folded thread and for a second page.
- **P2. Taint covers only this issue's thread.** D66 also names PRs from forks. That gap is declared and needs GitHub. A run also reads the parent issue's thread and GitHub PR comments and reviews, where anyone can write on a public repository. None of these taint. Before `Mode::Autonomous`: fork PRs (D66), plus outside authors of PR comments and reviews, and of the parent thread. Until then, shadow mode is the control.
- **P3. A gate agent can mint its own outcomes (`evidence.rs`, `verdicts`).** Every verdict comment by the judge role is a new outcome (`<KEY>:<gate>:<n>`), and the comment's current text is read live. An untainted CISO run could post two `approved` verdicts on its issue and cite both for its own lesson. With FOGO-115 N1 (the originating task's own outcomes count), that lesson can be promoted with no other task involved. Before `Mode::Autonomous`, choose at least one: never count the reflecting agent's own verdicts as evidence for its lessons; count one outcome per gate and round (a verdict followed by its status transition); ignore edited verdicts (comment `revision > 1`).
- **P4. The judge's role is read from mutable text (`threads.rs`, `role_of`).** The role is the `id:` of the agent's `instructions` front matter. Anyone who can edit an agent (a workspace admin, or an agent whose guard allows `multica agent update`) can make any agent a judge. Today no role's guard grants `agent update`; that is the control. Consider binding judges to the agent IDs Fogón installed for each role (its roster), not to the instructions text.
- **P5. The run variables are the trust root of N-A. Condition for step 2e.** The task check is only as strong as `MULTICA_TASK_ENV_FILE`. An agent able to write that file could name another of its recent runs (any of the last 20 the lookup searches) and so claim another issue. It could also set `MULTICA_SERVER_URL` in the file and send the token elsewhere. The code does not check that the token belongs to the task ID. At the first real run, confirm and record in D66 that the file lies outside every role's writable paths (not under the run's workdir). If Multica has a "whoami" or current-task endpoint for a `mat_` token, use it instead of the variables.
- **P6. Attachments are counted but never used (`ThreadComment::attachments`).** ADR-001 Defense 1 treats "an attachment from another agent" as untrusted. QA's evidence attachments carry raw output of the PR's build. D66 narrows this to attachments from non-members, which the author check already covers. Andrew should decide which rule holds. If ADR-001 holds, a comment by an agent with attachments should taint the run.

## Part 2c: the `brasa` CLI, export and import (PR #72)

- Pull request: fogondev/fogon#72, head `b0927fb` (`brasa/step-2c-cli` into `develop`). The only change since `bdf2c2f` removes a tracked `.DS_Store`.
- Scope: `brasa-core` `export`/`import` (`application/portable.rs`, `domain/portable.rs`), the new `brasa-cli` crate (`main.rs`, `commands.rs`).
- Scanners (`security`, run 47777547749): gitleaks pass, semgrep pass, trivy pass. Every other check (run 47777547963) passes too.
- Result: **approved**. 0 blocking findings, 5 non-blocking. **C1 is a condition for step 2e.**

### What was checked

- **What export lets out.** Only live episodic and semantic entries, and only those that are untainted, uncontradicted and not expired. Working notes, the archive, quarantine and events never leave. Each text is validated again after path stripping (secrets, links, commands, hidden characters), and failures are held back and counted on stderr. Records carry only version, profile, tier, text and pin: no agent, task or evidence.
- **Import.** `PortableEntry` uses `deny_unknown_fields`. Version 1 is required and the working tier is refused. Each text goes through `validate_text`, like any write. Exact duplicates (same profile, tier and text) are skipped. Entries are written with no provenance and logged as `written` by `human`, `imported from <file name>`. Rules get no expiry, and lessons get a fresh one.
- **Files.** Every command except `import` refuses a missing database, so reading never creates one. A created database is `0600` in a `0700` directory (`brasa-sqlite`). The import file has a 16 MiB cap. `doctor` fails when the database is group- or world-accessible.
- **Terminal output.** `show` prints entry text. Control characters other than `\n` and `\t` are removed at write time (`validate.rs:218`), and newlines are flattened, so stored text cannot carry terminal escapes.
- **Dependencies.** `clap`, `serde_json` and `tokio` are already workspace dependencies (`deny` passes). `brasa-cli` depends on no `fogon-*` crate (D62).

### Non-blocking findings

- **C1. Import, pin, resolve and forget are "a person's action" only if no agent can reach `memory.db`. Condition for step 2e.** The CLI has no notion of who runs it. Any process that can open the database can `brasa import` untainted, evidence-free semantic rules (and pin them), `resolve` contradictions, or `forget` entries. All of that is outside D63. A Developer agent can build and run the binary (`cargo run -p brasa-cli -- --db <path> import x`), so the control is the database path: when Fogón places `memory.db` (2e), it must lie outside every role's readable and writable paths, and the guard must deny it (and `BRASA_DB`) by name. Add a guard test. This extends the FOGO-115 N8 assumption ("agents do not get the file") to the CLI.
- **C2. Path stripping misses common forms (`domain/portable.rs`, `home_prefix`).** A home directory is stripped only when followed by a separator. `/Users/andrew` at the end of a text, or followed by `.`, `,`, `)` or `:`, keeps the name, and a unit test asserts that case. Also missed: `C:/Users/<name>/`, lowercase `c:\users\`, `/root/`, `~<name>/`, and the macOS and Linux account paths under `/private/var/` and `/var/home/`. ADR-001 says "local paths and user names are stripped". Fix: replace `/Users/<name>` (and the others) whenever the name ends at any character that cannot be part of a user name, matching the drive letter and `Users` case-insensitively. Test the end-of-text and punctuation cases.
- **C3. Import bypasses the semantic cap.** A file of up to 16 MiB can add any number of semantic rules to a profile. The semantic tier is pushed whole into every pack and `CLAUDE.md` (ADR-001, "push all, it has a cap"). Fix: refuse or hold back records beyond the profile's cap, or mark the profile as needing consolidation, and report it in the import summary.
- **C4. Imported entries are indistinguishable from earned ones.** Imported entries are untainted and carry no provenance, and their record's `pinned` flag is honored as is. Only the event log tells them apart. Consider a provenance marker (`source: import`) shown by `show` and `doctor`, and listing pinned records in the import summary so a person sees what they are pinning.
- **C5. Import size check is on metadata, not on the read (`commands.rs`, `import`).** `std::fs::metadata(...).len()` is 0 for a FIFO or `/dev/stdin`-like path, and `read_to_string` then reads without a limit. The impact is low: a person's own command. Fix: read with `take(MAX_IMPORT_BYTES + 1)`, as `fogon-brasa` does for the turn file.

### Still open from part 2b

None of P1–P6 (#71) is addressed in #72. P1 and P5 remain conditions for step 2e, and P2 and P3 for `Mode::Autonomous`.

## Part 2c fixes: C2–C5 (PR #73)

- Pull request: fogondev/fogon#73, head `532295a` (`brasa/step-2c-fixes` into `develop`).
- Scanners (`security`, run 47778826821): gitleaks pass, semgrep pass, trivy pass. Every other check (run 47778827054) passes too.
- Result: **approved**. 0 blocking findings. C3, C4 and C5 are fixed, C2 is fixed for every case I listed, and 2 non-blocking items are new (C2b, C6).

### Fixes

- **C2 fixed for the reported cases.** `/Users/<name>` and `/home/<name>` are stripped at the end of a text and before punctuation, and trailing dots are kept as sentence ends. `<drive>:` followed by `Users` with either slash, in any case, is stripped. So are `/root` (but not `/rootfs` or `/usr/root`) and `~<name>`. Tests cover each case.
- **C3 fixed.** A semantic record is refused when the profile's live rules plus the new text would pass `semantic_cap_bytes`. The check is redone per record, so a single import cannot step past the cap.
- **C4 fixed.** `entry_label` marks entries with no agent and no task as `by a person`. Only import writes such entries: notes, lessons and consolidations all set an agent, and promotion keeps the provenance it had. `brasa import` lists every pin it applied.
- **C5 fixed.** The read is capped with `take(MAX_IMPORT_BYTES + 1)`, non-UTF-8 input is refused, and a FIFO test covers it.

### Non-blocking (new)

- **C2b. A home directory after another path segment, or after `:`, still leaks the name (`domain/portable.rs`, `redact_paths`).** A home only matches where the previous character is not a path character, and `/` and `:` count as path characters. These keep the user name: `/System/Volumes/Data/Users/andrew/x`, `/mnt/c/Users/andrew/x` (WSL), `/var/home/andrew/x`, `HOME:/Users/andrew`. So does a Windows path with escaped backslashes (`C:\\Users\\andrew`, common in Rust or JSON snippets). Fix: match `/Users/<name>` and `/home/<name>` anywhere, since their leading `/` is already a boundary. Keep the boundary rule only for `~`, `/root` and the drive letter, accept `\\\\` as a Windows separator, and add these cases to the test table.
- **C6. `~<name>` also eats approximations (`redact_paths`).** `~10ms` and `takes ~5 minutes` become `~` and `takes ~ minutes`, because digits are name characters. This hurts export quality, not security. Require the name to start with a letter, and keep `~` followed by a digit.

### Open items

- C1: condition for step 2e.
- P1 and P5 (#71): conditions for step 2e. P2 and P3: before `Mode::Autonomous`. P4 and P6: open.

## Step 2e part 1: P1 and D67 (PR #75)

- Pull request: fogondev/fogon#75, head `7935aa2` (`brasa/step-2e-taint` into `develop`).
- Scanners (`security`, run 47781607723): gitleaks pass, semgrep pass, trivy pass.
- Other checks (run 47781607366): all pass except `test`. It failed on `fogon-cli::login::a_missing_url_or_workspace_names_the_flag`, the same flaky test seen in FOGO-115. This change does not touch it, and it passed in the same run's `coverage` job. It is not a security finding, but it needs a re-run before merge.
- Result: **approved**. 0 blocking findings, 3 non-blocking. P1 and P6 are closed.

### What was checked

- **P1 closed.** The comment list is requested with `fold=false`. A next-page cursor (`X-Multica-Next-Before`) now counts as a cut list, like `X-Comments-Truncated`. A body over 8 MiB is still a read error, and a read error means tainted. Tests cover the unfolded request and the cursor.
- **P6 closed by D67.** An agent comment with attachments taints the run when the author's role is in `reading_outside`. It also taints when the role cannot be told (no front-matter `id:`) or the role lookup fails. `tainted()` maps any error to `true`. Comments and attachments from non-members still taint (unchanged).

### Non-blocking findings

- **E1. `reading_outside` defaults to empty. Condition for the step 2e composition.** With `FogonHost::new(...)` alone, no role ever counts as reading outside text. That is correct today, because no role has `network: true`. But a composition that forgets the builder fails open the day one does. When `fogon-mcp` composes the host, derive the set from the installed role packs (`network: true`), not from a hand-written list, and add a test that a role pack with network makes its agents' attachments taint.
- **E2. D67 covers only attachments.** An agent of an outside-reading role can paste outside text into a comment body just as easily. Once any role has network, treat that role's comments like its attachments (or record in D67 why not).
- **E3. The run's own role is not checked.** When the running agent's own role reads outside text, the run itself is tainted whatever the thread says (ADR-001: "a run read untrusted text"). `FogonHost` knows its identity's profile: `tainted()` should return `true` when that profile is in `reading_outside`. Same timing as E1.
- Hardening, optional: if Multica ever returns a folded root (a dropped-reply count) despite `fold=false`, treating that field as `truncated` would make P1 robust to a server that ignores the parameter.

### Open items

- C1 and P5: conditions for step 2e.
- P2 and P3: before `Mode::Autonomous`.
- P4, C2b and C6: open.

## Follow-ups: E2/E3 on #75, C1/P5 (#76), C2b/C6 on develop

### #75, new commit `3a02f34` (E2, E3)

- Scanners (`security`, run 47782406431): gitleaks, semgrep and trivy pass. Every other check (run 47782406438) passes, including `test`.
- **E2 fixed.** When any role reads outside text, every agent comment needs its author's role. A comment by an outside-reading role taints, and an unknown role fails closed. With no such role, only attachments need the lookup, as before.
- **E3 fixed.** `is_tainted` returns `true` first when the identity's profile is in `reading_outside`. This assumes the profile name is the role id: the step 2e composition must build `Identity` that way (together with E1).
- Result: **approved**.

### C2b and C6: closed on `develop`

#73's final head `6256459` (merged as `9fdcb92`, on `develop`) matches `/Users/<name>` and `/home/<name>` anywhere, accepts `\\` as a Windows separator, and requires `~<name>` to start with a letter. The test table has every case from C2b and C6.

### #76, head `965e5aa` (C1, P5)

- Scanners (`security`, run 47782106837): gitleaks, semgrep and trivy pass. Every other check (run 47782106955) passes.
- The change: `BRASA_DB` joins the guard's credential tokens. New tests show that no role can reach `~/.fogon/brasa/memory.db` (its `-wal` file included) or `task-env.json` through Read, Write, Edit or Bash paths, including `$TMPDIR/..`, `$MULTICA_TASK_ENV_FILE` and `cd ..`. The guard diff is correct, and it is an improvement.
- Result: **approved as a change**. But **C1 and P5 are not closed** (G1).

#### G1. The guard sees the agent's tool calls, not the code the agent runs. Blocks the step 2e composition (agents using Brasa).

No OS sandbox is enabled for roles (`tools/runtime/fogon-runtime.sh:17`: "If a Claude Code OS sandbox is ever enabled for roles"). The roles that build and run code (Developer through `make test` or `cargo test`, DevOps, and QA, which runs the PR's own build) execute code they or the PR wrote, as the same OS user that owns `memory.db` and `task-env.json` (both `0600`, same owner). Such code can build the paths at runtime, without ever naming them, and then do this:

- **Write `memory.db` directly**: insert or edit semantic rules for any profile, for example the CISO's. That bypasses taint, evidence, `validate_text`, shadow mode and the event log. The rows are served in the next pack of that profile. This defeats D63 outright, and C1's "a person's action" no longer holds.
- **Rewrite `task-env.json`** in its turn: name another of the agent's runs, which reopens the N-A exploit (claim another issue's outcomes). The daemon rewrites the file on the next turn, but that is enough for the current one.
- **Read `memory.db`**: every profile's memory, quarantine and event log. A confidentiality issue, lower impact.

A prompt-injected Developer, or a PR whose tests do this and are then run by QA, is enough. This is the FOGO-80 lesson in the CISO memory ("model how an agent can author the input of a trusted tool"). My own C1/P5 conditions asked only for guard rules, so I missed it then.

Expected fix, before agents use Brasa (step 2e composition). Choose at least one:
1. **Enable the Claude Code OS sandbox for the code-executing roles.** Bash subprocesses may write only the run's workdir and the agent's own `$TMPDIR`, which is `.../multica-claude-warm-<id>/tmp`; its parent, which holds `task-env.json`, must not be writable. Add a read-and-write deny for `~/.fogon/brasa`. The Brasa MCP server is not spawned by Bash, so it keeps its access. `fogon-runtime.sh` already lists the paths that would need allowing (`~/.fogon/cache/sccache`, `~/.fogon/run`).
2. **Run the Brasa MCP server and `memory.db` under a separate OS user** that the agents' user cannot read or write.

For P5, add a server-side check where possible: resolve the token's own task (a Multica "current task for this token" endpoint) instead of trusting `MULTICA_TASK_ID` from a file. Then a forged file cannot name another run.

Also fix the D66 wording: "el guard no deja que ningún rol lo escriba" holds only for tool calls. State the sandbox (or the separate user) as the control once it exists.

### Open items

- **G1 (C1 and P5): blocks the step 2e composition.**
- E1 and the profile-equals-role assumption of E3: step 2e composition.
- P2 and P3: before `Mode::Autonomous`.
- P4: open.

## Step 2e part 3: OS sandbox for every role, D68 (PR #77)

- Pull request: fogondev/fogon#77, head `92432f7` (`brasa/step-2e-sandbox` into `develop`).
- Scanners (`security`, run 47784382333): gitleaks pass, semgrep pass, trivy pass. Every other check (run 47784382510) passes.
- Result: **rejected as the fix for G1**. 1 blocking finding (H1), 3 non-blocking. The diff only tightens what exists, so merging it does no harm. But G1 (C1 and P5) stays open until H1 is fixed. Rejection counter `fogon_rejects_security_review`: 1. The issue status and assignee are unchanged, as the human asked.

### What was checked

- `sandbox` in every role's `settings.json`:
  - It is `enabled` with `failIfUnavailable`, and `allowUnsandboxedCommands: false`, so there is no retry outside the sandbox.
  - Writes are allowed only to the workdir, the run's `TMPDIR` and the toolchain download caches.
  - `denyRead` covers `~/.fogon/brasa`, `~/.multica` and `~/.ssh`.
  - The network is a strict allowlist.
  - A test pins the block for every role.
- `task-env.json` sits in the parent of the run's `TMPDIR`, which is not writable, so P5 holds for code run in the sandbox.
- colima now shares only `~/multica_workspaces_fogon`, so a container can no longer mount `~/.fogon/brasa`.

### Blocking

**H1. The sccache server compiles outside the sandbox, so code from the workspace still runs unsandboxed (`tools/runtime/fogon-runtime.sh`, sccache block; `allowUnixSockets` `~/.fogon/run/sccache.sock`).** With `RUSTC_WRAPPER=sccache`, the client in the sandbox only forwards each `rustc` command (executable, arguments, environment, working directory) to the server, and **the server runs `rustc`**. The server was started by the runtime, outside the Claude Code sandbox, as the agent user. A proc macro defined in the workspace is loaded and executed inside that `rustc`, and any Developer can write one in a test crate or in a PR that QA then builds. A `-C linker=` or plugin argument does the same. That code can read and write `~/.fogon/brasa/memory.db`, `~/.multica` and `~/.ssh`. This is exactly the G1 path, now through the socket the sandbox allows.
- Location: `tools/runtime/fogon-runtime.sh` (`RUSTC_WRAPPER`, sccache server start), `crates/fogon-claude-code/src/install/render.rs` (`allow_unix_sockets`).
- Impact: D63 can be bypassed by writing `memory.db` directly, and N-A by rewriting `task-env.json`, from any role that runs `cargo` while sccache is installed (ADR-0012 option A, chosen on 2026-12-06).
- Expected fix (choose one):
  1. Run the sccache server inside an equivalent OS sandbox (`sandbox-exec` with the same read and write denies: `~/.fogon/brasa`, `~/.multica`, `~/.ssh`, the warm directories under `$TMPDIR`), with writes only to its cache directory.
  2. Run it as a separate OS user that cannot read or write those paths.
  3. Do not export `RUSTC_WRAPPER` and do not allow the socket for the roles until (1) or (2) exists.

  Add evidence: a proc macro that tries to read `~/.fogon/brasa` during a sandboxed `cargo build` fails.

### Non-blocking

- **H2. The Docker socket is unrestricted network access and write access to every run's workspace.** A container started through `~/.colima/default/docker.sock` is outside `strictAllowlist`. It can also write `~/multica_workspaces_fogon`, which holds every run's checkout: other agents' branches, the CISO's checkout before it commits a review. So every role with the socket effectively has network access, and under D67 its runs (and its agents' comments) should count as reading outside text. Allow the socket only to the roles that need containers, and include those roles in `reading_outside` (E1).
- **H3. `multica` runs unsandboxed and reads any path it is given.** `--attachment`, `--content-file` and `--description-file` are not checked by the guard; only `attachment download` is. A sandboxed build can create `./x -> ~/.fogon/brasa/memory.db` (creating a symlink in the workdir is allowed). `multica issue comment add <id> --attachment ./x` then posts the database into an issue, readable by the agent afterwards. Apply the `attachment download` rules to these read options (a regular file inside the workdir, no symlink). Also verify two things about `excludedCommands: ["multica *"]`:
  - a compound command (`multica version && cat ~/.fogon/brasa/memory.db`) must not run whole outside the sandbox;
  - agents invoke `"$MULTICA_CLI_PATH" ...` (the runtime brief), which may not match `multica *`. Then the CLI would run inside the sandbox, where `~/.multica` is unreadable and the server is not on the allowlist, and every agent would fail to comment. Test both before the rollout.
- **H4. Shared, writable download caches allow cross-run poisoning.** `~/.cargo/registry` (including the extracted `src/`, which cargo does not re-verify), `~/.cargo/git` and `~/.npm` are writable by every role's builds. One run can plant code that later runs of other roles compile. Prefer a per-run `CARGO_HOME`, with the shared cache populated by a trusted step outside the sandbox, or allow only the verified `.crate` archives (`registry/cache`) and let each run extract them.

### #77 round 2, head `4cd62db` (H1–H3)

- Scanners (`security`, run 47786098863): gitleaks pass, semgrep pass, trivy pass.
- Other checks (run 47786098875): all pass except `deny`. It fails on **RUSTSEC-2026-0649** (`serde_json` 1.0.154: deserializing a `RawValue` from a map skips JSON validation; fixed in 1.0.157). This is a new advisory against the whole workspace, not something #77 introduces. But `fogon-multica` uses `serde_json::value::RawValue` (`sync.rs`), so run `cargo update -p serde_json` on `develop`. Non-blocking for #77 (H5).
- Result: **rejected as the fix for G1** (round 2). 1 blocking finding (H1b). Rejection counter: 2.

#### Fixed

- **H3 fixed.** There are no excluded commands. `multica` runs inside the sandbox, with its run's token from the environment, `~/.multica` unreadable, and the orchestrator host (from the factory) added to the allowlist. `--attachment` and `--content-file` are now read under the role's `denyRead`. The `"$MULTICA_CLI_PATH"` mismatch is confirmed and recorded in D68.
- **H2, socket part, fixed.** The Docker socket is given only to roles whose `commands` include `docker`.
- **H1, partly fixed.** The sccache server now starts under `sandbox-exec`. It is denied `~/.fogon` (except its cache and `run/`), `~/.multica`, `~/.ssh`, `~/.config/gh` and every `task-env.json`, and it has no remote IP. The PR shows local evidence that a proc macro cannot touch the database or `task-env.json`.

#### Blocking

**H1b. The sccache server's sandbox is a deny-list: proc macros can still write the rest of the home directory, and so reach code that runs unsandboxed (`tools/runtime/fogon-runtime.sh`, the generated `sccache.sb`).** The profile starts with `(allow default)` and denies only five paths. A proc macro running in the server (from a Developer's crate, or a PR that QA builds) can therefore still:
- write files that later run **outside any sandbox** as the agent user: `~/.zprofile` or `~/.zshrc` (sourced by login shells), `~/Library/LaunchAgents/*.plist` (run by launchd), the user-owned Claude Code install (for example `~/.local/bin/claude` and its files), `~/.cargo/bin` and `~/.rustup` toolchains. The next session then runs that code without a sandbox and can read and write `memory.db` and `task-env.json`. G1 holds again, with one step of delay.
- reach the Docker socket (`~/.colima/default/docker.sock` is a Unix socket, not a remote IP). A container then has network access and every checkout, which also undoes the H2 socket split.
- reach other local services, such as the `ssh-agent` socket.

Expected fix: make the server's profile an allow-list for writes and the network.
- Use `(deny file-write*)` as the default, and allow only `~/.fogon/cache/sccache`, the server's socket, `~/multica_workspaces_fogon` (rustc writes outputs to each run's `target/`) and the temporary directories rustc needs (`/private/var/folders/...`, `/private/tmp`, `/dev/null`).
- Deny every `network-outbound` except binding and accepting on its own socket.
- Evidence: a proc macro compiled through the server fails to write `~/.zprofile` and `~/Library/LaunchAgents`, and fails to connect to `docker.sock`.

#### Non-blocking (round 2)

- **H6. What the sccache server can read is wider than what the roles can.** The server can still read everything except the five denied paths, including every role's `CLAUDE_CONFIG_DIR` and, through `(allow default)` Mach lookups, the login keychain (`security find-generic-password`). With no network, a proc macro could only smuggle that data out inside compiled output (the cache, or the run's `target/`), which the sandboxed role then reads and pushes to `github.com`. Align the server's read denies with the roles' (`denyRead`, plus the role config dirs), and deny `mach-lookup` to `com.apple.SecurityServer` and `securityd`.
- **H7. A shared cache the server writes is a cross-run channel (it extends H4).** A proc macro running in the server can write any entry into `~/.fogon/cache/sccache`, and other roles' builds then receive it. That is acceptable inside sandboxes, but no binary that runs **outside** a sandbox may be built with `RUSTC_WRAPPER` from this cache: not the guard, not the MCP servers (including Brasa's), not `fogon`. Build those as the admin or with `RUSTC_WRAPPER` unset, and state this in D68.
- **H5.** `cargo update -p serde_json` (RUSTSEC-2026-0649), as above.
- Still open, as the PR says: the network of Docker containers (the rest of H2) and H4.

### #77 round 3, head `9df75db` (H1b, H6, H7)

- Scanners (`security`, run 47787514564): gitleaks pass, semgrep pass, trivy pass.
- Other checks (run 47787514450): all pass except `deny`, which fails only on RUSTSEC-2026-0649 (H5). #78 (`aa2cc2f`) updates `serde_json` and changes only `Cargo.lock`.
- Result: **approved as a change**. H1b, H6 and H7 are fixed. **G1 is still open** because of a different path (J1), which blocks the step 2e composition. The rejection counter stays at 2.

#### Fixed

- **H1b fixed.** Writes in the sccache server profile are denied by default. Only the cache, `~/.fogon/run`, the workspaces, the user temp dir and a few device nodes are allowed, and `task-env.json` is denied last, so that rule wins. The network is denied except its own Unix socket. The PR's evidence: a proc macro failed all ten probes, each of which succeeded with an unsandboxed server, and a real build compiled 97 crates.
- **H6 fixed.** Reads are denied for `~/.fogon` (except the cache and `run/`), `~/.multica`, `~/.ssh`, `~/.config/gh`, `~/.claude` and `~/Library/Keychains`, and `mach-lookup` is denied for `SecurityServer` and `securityd`.
- **H7 recorded in D68.** Binaries that run outside a sandbox are installed by the admin and never built from this cache.
- **H2 (container network) and H4 (writable shared caches)** are decided by Andrew in D68 (FOGO-121, FOGO-122). H2 is accepted during shadow mode and closed before `Mode::Autonomous`, with P2 and P3.

#### Blocking for the step 2e composition (G1 still open)

**J1. Project-level Claude Code settings in a workdir run commands outside the sandbox.** Claude Code loads `<cwd>/.claude/settings.json` and `<cwd>/.claude/settings.local.json` (and `<cwd>/.mcp.json`) on top of the role's `CLAUDE_CONFIG_DIR`. Hooks, MCP servers, `statusLine` and `apiKeyHelper` defined there are processes Claude Code starts itself, **not under the OS sandbox** (the sandbox wraps the Bash tool). Three writers can plant one:
- the role itself: its sandbox allows writes to its own workdir, and the guard protects `~/.claude` but not `<workdir>/.claude`. The planted file takes effect at the next session in that workdir, which is the next turn on the same issue.
- the sccache server: its profile allows writes to every workspace, so a proc macro can plant one in **another** run's workdir.
- containers: H2, which mount every workspace.

Such a command then reads and writes `memory.db` and `task-env.json`, which is G1 again. A related, lower-impact case: `CLAUDE.md` in another run's workdir, written by the sccache server or a container, is prompt injection into that run without taint.

Expected fix, before agents use Brasa:
1. Make project settings unable to add commands. Use Claude Code's managed settings, installed by the admin, that allow only managed hooks and no project MCP servers, `statusLine` or `apiKeyHelper` (or the equivalent `CLAUDE_CONFIG_DIR` policy, if Claude Code honors it over project files).
2. Defense in depth: deny writes to `**/.claude/**` and `**/.mcp.json` in the roles' sandbox (`denyWrite`) and the guard, and in the sccache server profile (a regex deny after the workspace allow).

Evidence: a hook planted in `<workdir>/.claude/settings.local.json` does not run in the next session.

#### Non-blocking

- **J2. The sccache server may write the whole user temp dir** (`DARWIN_USER_TEMP_DIR`). That includes every warm directory except `task-env.json`, and any file the daemon or Claude Code keeps there for processes that run unsandboxed. Give the server its own `TMPDIR` (for example `$REAL_TMP/fogon-sccache`) and allow only that.

## J1 and J2: D69 (PR #79, stacked on #77)

- Pull request: fogondev/fogon#79, head `05eb794` (`brasa/step-2e-claude-config` into `brasa/step-2e-sandbox`).
- Scanners (`security`, run 47789673865): gitleaks pass, semgrep pass, trivy pass.
- Other checks (run 47789673916): all pass except `deny` (RUSTSEC-2026-0649, H5, fixed by #78).
- Result: **approved**. J1 is fixed in code and design, and J2 is fixed. **G1 closes when the D69 rollout is verified in a real Multica run (K1)**, a condition for the step 2e composition. The rejection counter stays at 2.

### What was checked

- **J1, primary control (D69).** Each agent starts Claude Code with `--setting-sources user`, so `<workdir>/.claude/settings.json` and `settings.local.json` are never loaded. The role's settings come from `CLAUDE_CONFIG_DIR` (the user source), under `~/.fogon/roles/<role>/`, which neither the roles' sandbox (not in `allowWrite`) nor the guard (`~/.fogon`) nor the sccache server (writes denied outside its cache and `run/`) can write. Multica's `--strict-mcp-config` already ignores `<workdir>/.mcp.json`. Local evidence: a planted `SessionStart` hook runs without the flag and does not run with it.
- **J1, second layer.** Guard W2 refuses Write, Edit and Bash redirections to any path with a `.claude` component, in any case, or named `.mcp.json`. A test covers it for all six roles. The sccache profile denies the same writes with a case-insensitive regex placed after the workspace allow, so the deny wins.
- **J2 fixed.** The server gets its own `TMPDIR` (`$DARWIN_USER_TEMP_DIR/fogon-sccache`, `0700`). Of the temp dir, it may write only that directory and a run's `multica-claude-warm-*/tmp/`. The warm directory itself and `task-env.json` are not writable. The temp path is escaped for the regex with `sed`. The PR's evidence: seven write probes denied, `memory.db` unreadable, and a real build of 106 crates.
- **Managed settings not used:** they would also disable the human's own hooks on the machine. That is reasonable, given the primary control above.

### Condition (blocks the step 2e composition)

- **K1. D69 is a rollout step, not code. Verify it as Multica runs it.** The control works only once each of the six agents carries `--setting-sources user` in its `custom_args`, and the evidence was a plain `claude -p`, not a Multica run (warm pool included). Before composing Brasa:
  1. confirm with `multica agent get` that every agent has the argument;
  2. repeat the planted-hook test inside a real Multica run of one agent (a `SessionStart` or `PreToolUse` hook in its workdir's `.claude/settings.local.json` must not run);
  3. record both in D69.

  If Multica reserves or drops the flag, the PR's own fallback applies: Brasa is not composed.

### Non-blocking

- **K2. The roles' own sandbox still allows writing `.claude/` in the workdir.** W2 covers the tool calls, but a build script or test run by the role can still write `<workdir>/.claude/settings.local.json`. With D69 that file is inert. As a third layer, add `.claude` and `.mcp.json` patterns to the sandbox's `filesystem.denyWrite` in the generated `settings.json`, if Claude Code accepts patterns there.
- **K3. A role's sandbox and the sccache server can still write any file in other runs' workspaces** (source files, `CLAUDE.md`): cross-run tampering and prompt injection without taint. These are accepted with H2 under shadow mode (D68). List them with H2 for the `Mode::Autonomous` work (FOGO-121).

## Step 2e composition (PR #80) and the rewritten D69

- Pull request: fogondev/fogon#80, head `6239101` (`brasa/step-2e-compose` into `develop`). #77, #78, #79 and #81 are merged.
- Scanners (`security`, run 47846882894): gitleaks pass, semgrep pass, trivy pass. Every other check (run 47846882867) passes.
- Result: **approved as code**. **L1 blocks rollout step 2** (loading each role's `mcp.json` into the agents' `mcp_config`, which is when agents start using Brasa). The rejection counter stays at 2.

### What was checked

- **`fogon-mcp serve`.**
  - Identity (space, profile = `--role`, agent) comes only from flags, so E3's profile-equals-role assumption holds.
  - `--outside-role` entries are validated as profile ids.
  - The database's directory must exist, and the store creates the file `0600`.
  - Task, taint and evidence come from `FogonHost`/`GateEvidence` over the run's own token (D66).
  - The server still opens no listener.
- **`fogon permissions install`.**
  - `mcp.json` carries `--db` and one `--outside-role` per installed policy with `network: true`, derived rather than hand-written, which closes E1.
  - The database path is resolved (a symlink out of `.fogon` is refused), must sit under the canonical `~/.fogon`, and its default directory is created `0700`.
- **Agents cannot change their own server.** Multica passes `--strict-mcp-config` with the agent's `mcp_config`, and roles cannot run `multica agent update` (guard).
- **`fogon memory`** wraps `brasa-cli` for the person (C1 holds: the database is unreachable from roles).
- **Retiring `fogon-markdown-memory` and `fogon-core::memory`** removes code. Nothing in the security review depends on it.

### The rewritten D69

Dropping `--setting-sources user` is justified: the flag also drops `CLAUDE.md` and `.claude/skills`, which Multica uses to deliver the task context. The remaining layers are guard W2 (tool calls), the roles' Bash sandbox (Claude Code's built-in protection of the workdir root) and the sccache profile.

#### L1 (blocks rollout step 2): a container can still plant project settings in **any** run's workdir, and shadow mode does not limit the impact.

- **Scope.** The PR describes the remaining path as "a container writing its own run's workdir". But colima mounts all of `~/multica_workspaces_fogon` (D68), so a container started by the Developer or DevOps (both have `docker`) can write `.claude/settings.local.json` into **every** run's workdir, the CISO's included. The guard cannot see inside the container (`docker run -v ...:/w img /w/script.sh`).
- **Impact.** The planted hook runs unsandboxed at that workdir's next session (a resumed run, `prior_work_dir`) and can write `memory.db` **directly**. Shadow mode (D63) gates promotions, but a row written into the database is served in the next pack at once, with no promotion. So "accepted under shadow mode" does not cover this path. It is G1 again, reachable by a prompt-injected Developer.
- **Also to check.** Besides settings files, `.claude/skills/*/SKILL.md` and `.claude/agents/*.md` are loaded from the project source, and recent Claude Code versions let skills and subagents declare hooks in their front matter. Confirm whether the sandbox's built-in protection covers the whole `<workdir>/.claude/`, or only the settings files. If it covers only the settings files, a role's own sandboxed build could plant a skill with hooks, without Docker.

Controls, any one before rollout step 2 (cheapest first):
1. **Mount the workspaces read-only in colima** (`--mount "$WORKSPACES"` without `:w`). Containers can still read the code. Outputs leave through `docker cp` to the role's workdir, which the host CLI writes inside the role's sandbox, where W2 and the built-in protection apply.
2. **Take `docker` away from the Developer and DevOps until FOGO-121.** The socket is then rendered for no role.
3. **Add an admin-owned launcher check.** Multica starts `claude` through a wrapper that refuses to start when `<cwd>/.claude/` holds anything besides what Multica writes there (today `skills/multica-platform/**`), or when `settings.json`, `settings.local.json`, `agents/` or `commands/` exists. Claude Code reads these at start, so this check fails closed whoever wrote the file.

Evidence for whichever is chosen: a container (or a sandboxed build, for the skill case) plants a `SessionStart` hook in another run's workdir, and the hook does not run in that run's next session.

### Non-blocking

- **L2. `--outside-role` follows `network: true` only.** Through Docker, the Developer and DevOps can reach any host (H2). Under D67 their agents' comments and attachments should taint like an outside-reading role's. This is consistent with H2's acceptance under shadow mode (taint gates promotion), but add Docker-capable roles to `outside` together with FOGO-121, or record in D67 why not.

### L1 fix (PR #82) and L2 on #80

- #82, head `a76158c` (`brasa/step-2e-readonly-mounts` into `develop`). Scanners (`security`, run 47848371689): gitleaks, semgrep and trivy pass. Every other check (run 47848371514) passes.
- #80, head `f3aadf3` (new commits `c6de966`, `f3aadf3`, docs only). Scanners (`security`, run 47848494227): gitleaks, semgrep and trivy pass. Every other check (run 47848494219) passes.
- Result: **approved**. L1 is fixed, and L2 is answered in D67. **G1 is closed, subject to M1 at rollout.** The rejection counter stays at 2.

#### What was checked

- **L1, containers.** colima now mounts `~/multica_workspaces_fogon` without `:w` (read-only). The PR's evidence, on a throwaway profile with the same VM and mount type: a container's write to `.claude/settings.local.json` through the bind mount fails with "Read-only file system", while builds, named volumes and `docker cp` still work. `docker cp` writes through the host CLI inside the role's sandbox, where W2 and the built-in protection apply.
- **L1, skills and agents.** With the sandbox on, creating `.claude/skills`, `.claude/agents`, `.claude/commands` or `.claude/hooks` in the workdir fails with "Operation not permitted" (Claude Code 2.1.337). The built-in protection covers the whole root `.claude/`. D69 records it.
- **L2.** D67 records why the Docker roles do not count as reading outside text. Counting them would taint every Developer and DevOps run, so shadow mode would measure nothing. Promotions stay human-approved in shadow mode (D63). H2 closes with FOGO-121 before `Mode::Autonomous`, or those roles start counting. Accepted: taint gates promotion, and the person still approves promotions.

#### Condition at rollout

- **M1. Verify the read-only mount on the live VM.** colima keeps the mounts of a VM that already exists, and the runtime only runs `colima start` when colima is not running. So the fix takes effect only after `colima stop` and a runtime restart (rollout step 1). After the restart, as the agent user:
  - `docker run --rm -v ~/multica_workspaces_fogon:/w alpine touch /w/x` must fail;
  - so must a `--privileged` container's `mount -o remount,rw` of the share (lima's vz driver should enforce read-only on the host side; confirm it);
  - `docker run --rm -v ~:/h alpine ls /h` must show nothing outside the workspaces.

  Record the result in D68. Hardening, optional: have the runtime check the mount mode (`colima list --json`, or the write probe above) and refuse to start the daemon if the share is writable, so a forgotten `colima stop` fails closed.

#### Open items, unchanged

- P2, P3, H2 (container network and the Docker roles' taint, FOGO-121) and K3: before `Mode::Autonomous`.
- H4 (FOGO-122) and P4.

### Runtime fix after rollout (PR #84)

- Pull request: fogondev/fogon#84, head `9c412fb`. `security` run 47855451345: gitleaks pass, semgrep pass, trivy pass. Result: **approved; M1 closed.**
- `fogon-runtime.sh` stops any earlier sccache server and removes its socket before starting the sandboxed one. A role's client cannot take the socket: `~/.fogon/run` is not writable from any sandbox.
- M1 verified on the agent's VM: a write to the share fails ("Read-only file system"), a `--privileged` remount with write access fails ("Operation not permitted"), and `-v $HOME:/h` shows only `multica_workspaces_fogon`.
- **N1 (rollout regression).** Multica's worktrees keep their git data in the daemon's bare repository, outside the workdir, so no role could fetch, commit or push. Allowing writes to the bare repository would have reopened G1, because the daemon runs git there unsandboxed.
- **N2.** D66 still said C1 and P5 were open.

### D70, own clone per run (PR #85)

- **First round** (`88fd610`; `security` run 47858046024: gitleaks, semgrep and trivy pass). `repo checkout` stopped being grantable for every role.
  - **P1:** a `git clone` from inside the role's sandbox fails, because the sandbox keeps `.git/hooks` and `.git/config` read-only. That protection must stay.
- **Second round** (`37849a2`; `security` run 47861077922: gitleaks, semgrep and trivy pass). `fogon prepare-run`, a `UserPromptSubmit` hook in the admin-written settings, clones outside the sandbox with an empty template. URLs are restricted to plain `https://` characters and quoted. Roles never write `.git/config` (`switch --no-track -c`, `push origin <branch>` without `-u`).
  - **Q1:** the clone base was the event's `cwd`, which the role moves with `cd`; a check-then-clone race was also possible.
  - **Q2:** existing run directories kept the old worktree, so the hook skipped them.
- **Third round** (`d96b164`; `security` run 47862028221: gitleaks, semgrep and trivy pass). The base is a canonical `CLAUDE_PROJECT_DIR`. Git writes only in a private 0700 staging directory under `~/.fogon/run`, and one `rename(2)` puts the clone in place without following links. **Q1 closed.**
  - **Q3 (non-blocking):** a clone killed by the 300 s timeout leaves its staging copy on disk.

### Live evidence after the D70 rollout: N1, P1 and Q2 closed

#85 merged as `7534ba5`. Andrew installed `fogon`, applied `fogon sync` and `fogon permissions install`, moved the old checkouts aside and pruned the worktrees (P2, Q2).

- **Developer**, FOGO-123, run `01a2516c`:
  - the hook cloned fogon and fogon.dev, and the run used no `repo checkout`;
  - `git switch --no-track -c`, `commit` and `push origin fogon/FOGO-123` worked inside the sandbox;
  - draft PR fogondev/fogon#86 (`84c4d56`, one file, `docs/PROGRESS.md`).
- **CISO, this run:**
  - the hook cloned both repositories into the run directory, and the clone has no `.git/hooks` directory;
  - `git fetch`, `git switch --no-track -c review-116 origin/review-116`, and this commit and push, all inside the sandbox.
- **Not shown from a role:** a direct write to `.git/config` or `.git/hooks`. In this role the guard refuses it before the sandbox sees it ("writing git internals", "changing git configuration"), so this layer was not exercised directly. The sandbox's refusal was seen in round one: the clone failed writing `.git/hooks` with "Operation not permitted".

Open, unchanged:
- P2, P3, H2 (FOGO-121) and K3: before `Mode::Autonomous`.
- H4 (FOGO-122) and P4.
- Q3 (hygiene).

### Context pack before every turn (PR #87, Brasa step 3, D64)

- Pull request: fogondev/fogon#87, head `c060256`.
- Scanners (`security`, run 47875693687): gitleaks pass, semgrep pass, trivy pass.
- Other checks (run 47875693744): architecture, deny and lint pass. test and coverage were still pending when I read them.
- Result: **approved**, no blocking finding.

#### What was checked

- **Inputs.** The hook's identity, database, budget and outside roles all come from flags that `permissions install` writes into the admin-owned `settings.json`; paths needing quoting are refused, as for `mcp.json`. The hook event on stdin is read and discarded. The task comes from the run (D66), never from the role.
- **Output.** stdout carries only `render_pack` for the role's own profile and the run's issue, framed as data. It is the same text the `context_pack` tool already returned to the role, so nothing new crosses the sandbox: the database stays unreadable to the role, which sees only its own pack. Errors go to stderr as one line without secrets; the token is never printed.
- **Never blocks a turn.** Flag errors, a bad role, a budget out of range (100 to 100000), no run and an unreadable database all exit 0 with nothing on stdout (tests). `serve` still fails closed on bad flags (exit 2).
- **Writes.** Only the `served` events the tool already logs, made by admin-installed code. The 60 s timeout is bounded.

#### R1 (non-blocking, pre-existing, verify): can a role rewrite the run's `task-env.json`?

- **Where it lives.** D66 places the file at `$TMPDIR/multica-claude-warm-<id>/task-env.json`, and the role's sandbox allows writes to its `TMPDIR`. If that is the same directory, code a role runs can rewrite `MULTICA_TASK_ID` before a turn. The pack, the server and `GateEvidence` would then serve and judge another issue, and the taint would be computed for that issue too.
- **Impact.** "The agent never declares the task nor the taint" (D66) would no longer hold. A role could pick an untainted issue, or cite another issue's outcomes in `reflect`.
- **Not new in #87.** The server already re-reads the file on every call; this PR only adds one more reader. I could not check it from my run, because the guard refuses reading that path.
- **Expected.**
  1. From a Developer run, show whether `$TMPDIR/multica-claude-warm-*/task-env.json` exists under the sandbox's writable `TMPDIR` and whether appending to it fails.
  2. If it does not fail, deny writes to `multica-claude-warm-*` in the generated sandbox (and reads, if the token should not be visible), or have Fogón cross-check `MULTICA_TASK_ID` against Multica (the run's agent must be the installed agent).

### Reflection wakeups and end-of-turn check (PR #90, D71)

- Pull request: fogondev/fogon#90, head `e658076`.
- Scanners (`security`, run 47881939989): gitleaks pass, semgrep pass, trivy pass.
- Other checks (run 47881939947): architecture and deny pass. lint, test and coverage were still pending when I read them.
- Result: **approved**, no blocking finding.

#### What was checked

- **The new write outside the sandbox.** `POST /api/issues/{id}/wakeups` is sent with the run's own token. The issue comes from `run_issue` and the agent from the run. The body is fixed: an `issue_field` condition `status == done`, `mode: once`, and an instruction built only from the issue key (as Multica returns it) and the profile (from flags). Nothing from the role, the prompt or the issue's text reaches it. It never runs on a `done` or `cancelled` issue, so the reflection run does not re-schedule itself. Listing the issue's wakeups first, including spent ones, gives one wakeup per agent and issue, and the list read is bounded by `MAX_LIST_BYTES`. A failure is one stderr line, and the pack still arrives.
- **The `Stop` hook.**
  - It blocks only when the issue is `done` and this agent has no `Closed` event in Brasa.
  - It blocks at most once per stop (`stop_hook_active`), and any error lets the turn end. A run cannot be trapped (tests).
  - The block reason is fixed text plus the key and the role.
- **`IssueRef.status`** comes from the same `GET /api/issues/{id}`. When it is missing, it is treated as not finished: at most one wakeup is registered, and the spent-wakeup check stops repeats.
- **Roles.** A role without `issue wakeup create` now gets one wakeup per issue through admin code. The content is fixed and the target is its own agent, so it gains no new ability.

#### Non-blocking

- **S1 (widens R1).** If R1 holds (a role can rewrite `task-env.json`), a role could also choose the agent and issue of the reflection wakeup. The instruction stays fixed, so the impact is one extra reflection run of another agent on a done issue. It closes together with R1.
- **S2 (hygiene).** Two concurrent turns of the same agent on one issue can both see no wakeup and register two. The second reflection run finds the task already closed (`reflect` refuses: "already closed its part"), so the only cost is one wasted run.

### Contract 1.3.0, emulator 1.2.0 and the reflection-cycle test (PR #91, stacked on #90)

- Pull request: fogondev/fogon#91, head `5883c54`.
- Scanners (`security`, run 47883323581): gitleaks pass, semgrep pass, trivy pass.
- Other checks (run 47883323814): architecture and deny pass. lint, test and coverage were still pending when I read them.
- Result: **approved**, no blocking finding.

#### What was checked

- **`POST /_emulator/issues/{id}/status`.**
  - The bearer check runs before the route, so the endpoint needs the seed token. The emulator binds `127.0.0.1` only, with bodies of at most 8 MiB and at most 64 connections.
  - The body is closed (`status` only) and the status must exist in the catalog. A missing issue gives 404, and the request is logged without the token.
  - It is a dev tool. Nothing in production calls it, and the real adapter has no such path.
- **The run endpoints in the contract.** Each operation lists exactly what the adapter sends (fixed queries `limit=20` and `fold=false`, `X-Workspace-ID`) and the only fields it reads.
  - Unread fields are named: the comments' other fields, and a wakeup's `enabled`, `fire_count` and `instruction`.
  - The adapter writes wakeups only for the run's own agent, with fixed text. `WakeupWrite` is closed (`additionalProperties: false`, constants for `kind`, `mode` and `timezone`).
  - A cut or paged comment thread is read as untrusted (D66).
- **S2 closed.** The reflection instruction now tolerates a part that is already closed.
- **Emulator parity.** Wakeups are not deduplicated, and a condition that already holds fires at once, as in Multica. The end-to-end test runs the real `fogon-mcp` binaries against it.

#### Non-blocking

- **T1 (contract hygiene).** `bearerAuth` still describes only the personal access token (D32, full account). The run endpoints use the run's task token (`mat_`), which has another scope and lifetime. Add a second scheme, or a note, for the task token, saying it is read per call from the run and never stored or logged. Also state there what the adapter already does in code: redirects are never followed (`redirect::Policy::none()` in `fogon-multica`), so the token never reaches another host.
- **T2 (dev tool).** `createIssueWakeup` in the emulator appends without a cap. That is fine for a loopback test tool, but worth a limit if the emulator ever serves long demos.
- **T3 (note).** `listAgentTasks` looks for the run among the agent's 20 newest. An agent with more than 20 newer runs would not find its own run. It fails closed (no pack, treated as tainted, no wakeup), so this costs function, not safety.

### D71 amendment (PR #93) and one-step host rollout (PR #92)

#### PR #93: reflection at `ready_for_human`, approved

- Head `9f11816`. `security` run 47889737567: gitleaks pass, semgrep pass, trivy pass.
- **Wakeups.** No wakeup is created at `ready_for_human`, `done` or `cancelled`, so a reflection run never re-schedules itself. The `Stop` hook asks for the reflection at `ready_for_human` and `done`, still at most once and fail-open. The instruction remains fixed text. The emulator now models Multica's close-time cleanup; the "created on a closed issue" case is marked as assumed, not observed.
- **V1 (non-blocking).** Lessons are now written before the human's decision at The Pass, so the merge or a rejection by the human is never among the outcomes they cite. When the human rejects or sends back a PR, earlier lessons from that task may teach the opposite of what happened. Expected: let a later `done` without merge, or a return to `in_dev`, mark that task's lessons as contradicted, or keep them out of promotion until the issue closes merged.

#### PR #92: one-step rollout, **rejected** (U1 blocking)

- Head `83fbe4a`. `security` run 47887073295: gitleaks pass, semgrep pass, trivy pass. The other checks pass too.
- **U1 (blocking): a passwordless root helper that reads user-controlled paths as root.**
  - `/usr/local/sbin/fogon-rollout` runs as root for `andrewortiz` with NOPASSWD.
  - **Binaries.** It checks that `$REPO/target/release/{fogon,fogon-mcp}` is not a symlink (final component only), then has root `install` it into `/usr/local/bin` with mode 755. Every directory on that path is owned by `andrewortiz`. A process running as `andrewortiz` can swap the file for a symlink between the check and the copy, or point `target`/`release` elsewhere, so root copies any root-only file to a world-readable path. That is an arbitrary root-file read: `/var/db/dslocal` password hashes, the System keychain.
  - **`.env`.** It is opened by root (`< "$REPO/.env"`, same check-then-open race) and fed to `eval` in a shell running as `fogon`.
    - Any process running as `andrewortiz` gets code execution as the agent user, with no password: the GitHub, Claude and Multica tokens and `memory.db`.
    - A root-only file swapped in for `.env` echoes back through zsh's errors.
  - **Who runs code as `andrewortiz`.** The `cargo build` of brigade-written branches (build scripts, proc macros) and Andrew's own assistant, so this is not only Andrew. Before NOPASSWD every one of these steps needed his password.
- **Expected fix.**
  1. Read every source **with the invoking user's rights, never root's**. Root writes only the destination: for example `sudo -u "$SUDO_USER" cat "$REPO/target/release/$bin" > "/usr/local/bin/.$bin.new"`, then `chmod`/`chown` and `mv -f`. Or have the user stage the files and let root take them only through a descriptor opened by the user.
  2. Never `eval` the `.env`. Read it as `$SUDO_USER` and pass only an allow-list of keys (the orchestrator URL and token variables), parsed as `KEY=value`, into an `env` for `fogon permissions install`.
  3. Optionally, record the SHA-256 of what was installed and refuse binaries not built from a commit on `develop` (`git -C "$REPO" merge-base --is-ancestor HEAD origin/develop`, run as the user). Then a branch under review cannot become the guard by a single command.
  4. Evidence: a symlink swapped into `target/release/fogon` (or a loop racing it) installs nothing readable from a root-only file, and a `.env` with `$(id)` runs nothing.
- **Rejection count.** It reaches 3 (D19). The role would move the issue to `blocked` and assign it to the Chief of Staff, but Andrew's standing instruction on this issue forbids changing status or assignee, so the escalation is his call.

### PR #92 re-review: U1 closed

- Head `f68e5a2`. `security` run 47890357671: gitleaks pass, semgrep pass, trivy pass.
- Result: **approved; U1 closed.**

#### What was checked

- **Binaries and `.env`.** Both are read by `sudo -u "$SUDO_USER" /bin/cat --` into a root `mktemp -d`, then installed from there. A link to a root-only file now fails with the user's rights, and nothing is copied (the run exits 1).
- **The `.env` is never sourced or `eval`'d.**
  - `env_pairs` keeps only `MULTICA_URL`, `MULTICA_API_TOKEN` and `MULTICA_WORKSPACE`, with literal values; the key sits in a quoted `case` pattern.
  - Each pair is one argv element of `env -i`, so it cannot add other variables. `PATH` is fixed and `HOME` comes from `dscl`.
  - The test feeds `$(...)`, backticks, `PATH` and `BASH_ENV` and confirms that nothing runs and only the three keys pass.
- **Sudo scope.** The NOPASSWD rule covers only the root-owned helper, which takes no arguments.

#### Non-blocking

- **W1.** `mktemp -d` takes `$TMPDIR` if sudo keeps it. If that were the user's `/var/folders/.../T`, the user could rename root's work directory and put a directory of links in its place before `install`, which would bring back the root read. macOS's default sudoers does not keep `TMPDIR`, so `/tmp` (sticky) is used, but the helper should not depend on it. Use `mktemp -d /private/tmp/fogon-rollout.XXXXXX` (or a root-owned directory) explicitly.
- **W2.** `if ! as_user .env | env_pairs` checks the status of `env_pairs`, not of `cat`. An unreadable `.env` gives an empty environment instead of the intended message. `permissions install` then fails on the missing variables, so this fails, just less clearly.
- **W3 (residual, accepted by design).** The binaries are whatever the checkout built. With NOPASSWD, any process running as `andrewortiz` (including the build script of a brigade branch) can install itself as the guard and the hooks of every agent without a prompt. Anything that can already run as `andrewortiz` reaches a lot either way. Recommended before `fogond` takes over: refuse to install unless `HEAD` is on `origin/develop` (checked as the user), or record the hash and show it for confirmation.
