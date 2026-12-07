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
