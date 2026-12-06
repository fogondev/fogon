# FOGO-53 security review

- PR #30 (`fogon/FOGO-53` -> `develop`), reviewed at `bcc6a29` (code at `53d9ea8`).
- Scope reviewed: items 1, 2, 4, 5, 6, 12, 13. Item 3 is not done (needs a human decision); items 7–11 are deferred to a second PR after #27. Neither is a security gap of this PR.
- Threat model: none was written for this issue (it skipped `design_review`). The review is against the original findings in `FOGO-44`, `FOGO-45` and `FOGO-49` security reports.

## Scanner results (CI `security` workflow, run 47635562941, head `bcc6a297`)

| Scanner | Outcome |
|---|---|
| gitleaks | pass |
| semgrep (`p/default`) | pass |
| trivy | pass |

No high or critical result to explain.

## Manual review

- **Items 1–2 (cost overflow):** every row counter uses `checked_add`; `add` and `merge` now refuse a cost whose micro-USD does not fit in `u64` (`Cost::fits`), so an oversized cost becomes an error, not "no cost". Tests cover both paths. OK.
- **Item 4 (oversized timeline):** a new `Failure::TooLarge` is only produced by `read_capped`, which runs after `call` already mapped 401/403/404/non-2xx. So an auth or server error cannot be mistaken for a skip. Only the timeline call uses `read_unless_too_large`; every other read still fails closed. The skip is marked `truncated: true` and the warning only contains the validated issue UUID. OK.
- **Items 5–6 (activity ID):** the ID is checked as 1–128 `is_ascii_graphic` bytes before `RemoteId::new`; warnings go through the existing `label` sanitizer. The new test feeds an OSC/BEL/RLO sequence and a 129-byte ID and asserts that no control or bidi character reaches a warning. OK.
- **Item 12 (symlink at apply time):** `apply_init_project` re-runs `symlink_on_path` over every component before each `Create`/`Append`. OK, see N1.
- **Item 13 (closing hint):** `directories_to_commit` drops a top-level directory whose every file was skipped as a symlink. Output only. OK.
- No new dependency, no gate config changed, no secrets, no new error text that includes request data.

## Findings

- **N1 (non-blocking):** `crates/fogon-core/src/factory/application/init_project.rs` apply loop. The re-check is check-then-write, so a link created between the check and the write is still followed (TOCTOU). It narrows the window the issue asked about; it is not a full fix. The full fix would be opening with `O_NOFOLLOW` / `openat` relative to a directory handle in the `Files` adapter. Low impact: the attacker would need write access to the user's own repository during `fogon init project`.

## Verdict

Approved: zero blocking findings, all three scanners pass on the head commit.
