# FOGO-92 security review: approved

Gate: security_review. Reviewer: CISO. Date: 2026-12-08.
Pull request #114 (`fogon/FOGO-92` → `develop`), head `2765d97d0b7e2fa67f9a75505c1c699515888ab1`.
Threat model: `.fogon/reviews/FOGO-92-design.md` (pass 3). QA report: `.fogon/reviews/FOGO-92-qa.md` (approved,
server criteria `PASS (CI)`).

## Scanners (CI, on the head)

| Scanner | Run | Job | Outcome |
| --- | --- | --- | --- |
| gitleaks | `security` 48098519581 | 147591122341 | pass |
| semgrep (`p/default`) | `security` 48098519581 | 147591122825 | pass |
| trivy | `security` 48098519581 | 147591122831 | pass |

`gh run view 48098519581`: `headSha` 2765d97, conclusion `success`. The `ci` run 48098519208 on the same head is also
green: architecture, coverage, deny, lint and test. The PR does not touch `.gitleaksignore`. Its fixtures are built
with `concat!` (`crates/fogon-daemon/tests/api.rs:3094-3095`).

## Dependencies

No new production dependency. `async-trait` is added as a dev-dependency of `fogon-daemon` only; it is already a
workspace dependency.

## Every spec control, checked against the code path

| Spec control | Where in the code | Verdict |
| --- | --- | --- |
| Only `seq`, `type`, `tool`, `created_at` and the input's `file_path`, `notebook_path`, `path` and `command` are parsed. Each text field is cut to 256 bytes | `fogon-multica/src/line.rs:28-65` (serde structs with no other fields; `cut`) | ok (S1) |
| 32 MiB cap enforced while streaming | `fogon-multica/src/lib.rs:335-347` (`read_capped`: `Content-Length` check, then a running total per chunk, stops before it is exceeded); `line.rs:25,121` | ok |
| Sort, de-duplicate, drop `seq` ≤ `after` | `line.rs:92-102` | ok |
| 404 becomes `NotFound`, everything else `Failed` | `line.rs:104-109` | ok |
| `work_dir` only from the top-level field of the matching run | `line.rs:127-147` | ok |
| Path rule is lexical, with no I/O | `fogon-core/src/line/domain/path.rs:51-62` (`strip_prefix` only; `fogon-core` has no I/O, the architecture check is green) | ok |
| Degenerate work directory is unknown (N4) | `path.rs:65-74`: relative, trailing `/`, over 512 bytes, fewer than 3 segments, empty, `.` or `..` segment | ok |
| `/w/rx`, the work directory itself, `//` | `path.rs:57` (prefix plus a required `/`), `path.rs:87` (empty segment) | ok |
| Cut path, over 160 characters, charset, deny-list, every segment unchanged by `scrub` | `path.rs:53, 76-88, 115-122` | ok |
| Opaque runs of 16 or more, with base64url counted (N1, P1) | `path.rs:89-97, 104-112` | ok |
| Only the path slot can hold `/` (N2) | `summarizer.rs:92-129` (`ShownPath` is the only value with `/`; program allow-list; `[a-z0-9_-]` and `[A-Za-z]` names) | ok |
| Line pipeline: per-piece `scrub`, then `one_line(120)` | `summarizer.rs:133-136` | ok |
| `failed` is always false; tool output never read | `engine.rs` `line_json` (`"failed": false`); no `output` field in `MessageRow` | ok |
| At most 20 reads per cycle, oldest first | `fogon-daemon/src/line.rs:84-112` (`take(READS_PER_CYCLE)`) | ok |
| A run that leaves the snapshot is dropped (P2) | `line.rs:86` (`retain`) | ok |
| A failed read goes to the back; given up after 3 failures or a 404 (P2) | `line.rs:140-149, 182-184` | ok |
| At most 500 given-up IDs | `line.rs:118-126` | ok |
| 50 lines per station, 50 events per run per cycle | `line.rs:162-175` | ok |
| No events in the baseline cycle | `line.rs:168`, `engine.rs` `track(&next, baseline)` | ok |
| A failed read does not touch `collector.failed` or `health` | `engine.rs` `track` runs after the status lock is released and only appends `station.action` | ok |
| No lock held while reading upstream | `engine.rs` `track`: `plan` and `apply` take the lock in separate statements; `fetch` runs between them | ok |
| Only factory agents' runs | `metrics/domain/events.rs` `run_view` maps the agent through the factory's agents (`None` otherwise), and `track` drops runs with no agent | ok |
| Actions: agent must be a burner; `run` must be a UUID of that agent in the snapshot | `engine.rs` `actions` (burner check, `is_uuid`, then `find` among the agent's runs only) | ok |
| At most 2 on-demand reads; 10 s wait, then `502` (P3) | `engine.rs` `actions` (`Semaphore::new(2)`, `timeout(slot_wait, acquire_owned)`). The test override only exists with `test-credential-store` and `debug_assertions` | ok |
| Error messages are fixed text, never echo input or `work_dir` | `app.rs` `line_response`; `engine.rs` `LineFailure::Upstream(&'static str)` | ok |
| `work_dir` never leaves the daemon | It is used only by `summarize`; no `json!` contains it. AC31 test `api.rs:3342` asserts `/work/space` appears nowhere | ok |
| Setup mode answers `409` | `app.rs` `line`, `line_actions` | ok |

## Findings carried from the design review

- Q1 (copied `untrusted.rs`): resolved. CH1 merged first. The PR does not change
  `crates/fogon-core/src/shared/domain/untrusted.rs`, so it is `develop`'s reviewed version (AC30c holds trivially).
- Q2 (FOGO-98 premise): not this PR's scope. Still open on FOGO-98; I will check it at its design review.

## Blocking findings

None.

## Non-blocking findings

- **S1. Peak memory per read is about twice the stated 32 MiB.**
  - Where: `fogon-multica/src/line.rs:120-124`.
  - What happens: the capped body (up to 32 MiB) is decoded into `Vec<Box<RawValue>>`, which copies each element
    once more. So a read can hold about 64 MiB until it returns. With the tracker and 2 on-demand reads running at
    once, that is under about 200 MiB.
  - Exposure: none. `content` and `output` stay only in those transient buffers and are never logged or returned.
  - Fix: decode straight into `Vec<MessageRow>`, so serde skips unknown fields without copying them.
- **S2. A malformed actions query gets axum's plain-text 400.**
  - Where: `app.rs` `line_actions` takes `Query<ActionsQuery>` instead of the shared `Params` handling.
  - Effect: a malformed query string (for example a duplicate `run`) gets axum's plain-text 400 instead of the
    contract's error shape. The other routes use the contract shape and never echo the query (AC27d).
  - Fix: use `Params`, as the other routes do.
- **S3. Work-directory reads are not shared per issue.**
  - Where: `fogon-daemon/src/line.rs:216-222`.
  - Effect: the work directory is read once per job, not once per issue per cycle as the spec says. It is still
    bounded by 20 reads per cycle, so the spec's call bound holds.
- **S4. The daemon-level AC31 test does not seed a fake Multica (`mul_`) token in tool inputs.**
  - Where: `api.rs:3094-3126`.
  - Coverage today: the core property test (`summarizer_tests.rs::no_fixture_secret_reaches_a_line`, every CH1 prefix)
    covers that prefix.
  - Fix: add it to the daemon seed the next time this test is touched.

## Verdict

Approved: no blocking finding, and every scanner passed on the head.
