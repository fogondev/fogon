# FOGO-23 security review (sync A: compute the plan)

- Pull request: #8 (`fogon/FOGO-23` → `develop`), head `d197487`
- Threat model: `.fogon/reviews/FOGO-22-design.md` (approved round 2) and `.fogon/specs/FOGO-22.md` "Security"
- Verdict: **approved**, 0 blocking findings, 5 non-blocking

## Scanners

The scanners are not installed on this runtime (`semgrep`, `gitleaks`, `trivy`: command not found). I used the
CI security workflow results for the same head commit (`d197487`), which run the same rulesets as the role
procedure (logs read with `gh run view 47584059564 --log`):

| Scanner | Command (CI) | Result |
| --- | --- | --- |
| semgrep | `semgrep scan --config p/default --error --metrics off` | 405 rules on 144 files: **0 findings** (0 blocking) |
| gitleaks | `gitleaks` over git history | 74 commits scanned: **no leaks found** |
| trivy | `trivy fs .` (vuln, secret, misconfig; HIGH,CRITICAL; exit-code 1) | **pass**, no HIGH or CRITICAL |

No new crate: `Cargo.toml` and `Cargo.lock` are untouched by the diff (AC23).

## Hand review against the threat model

| Control (spec / design review) | Where | Result |
| --- | --- | --- |
| Repo URLs `https://` only, no user info, query, fragment, leading `-`, whitespace or control chars, ≤ 2048 (FOGO-17 N4) | `shared/domain/repo_url.rs`, `load.rs` (`memory.repo`, `projects[].repos`) | OK; error never echoes the URL |
| `runtimes[].machine` and `agents[].display_name` validated | `load.rs` `machine_ok`, `display_name_ok` | OK: machine is `[A-Za-z0-9._-]{1,63}`; display name 1–64 chars, no control chars |
| Embedded pack, no run-time read of `roles/` (D46) | `fogon-yaml/src/pack.rs` (`include_str!`) | OK; `roles/` and `templates/workflow/` are not modified by the diff |
| Preamble placeholders expanded in one pass | `desired.rs` `render_preamble` | OK: a value that looks like a placeholder is not expanded again |
| Personality under its own heading | `desired.rs` `personality_block` | OK, as accepted in the spec |
| Ownership: only tracked IDs are updated or archived; collisions with unmanaged names block | `planner.rs` `plan_agent`, `create_workflow`, `create_project` | OK (AC6, AC8) |
| N2: writes only to IDs in this snapshot | `planner.rs` `load` (`agent_ids`), `plan_agent`, `plan_one_project` | OK; a row whose ID is not live is planned as a create (AC25) |
| D1: repo detach is a delete under DELETES, counted for `--confirm-deletes` | `planner.rs` `plan_detaches`, `plan_text.rs` | OK; detach is by resource ID, one line per resource (R1, detach half) |
| N1: match on daemon-proposed `name`, not `custom_name`; a bound runtime on another daemon blocks | `planner.rs` `resolve_runtime` | OK (AC24); two matches block |
| Registry: only URLs sync added are removed; `raw` never built by the core | `planner.rs` `plan_registry` | OK (R2: the core does not touch `raw`) |
| AC7 / R3: Multica text quoted in plan lines and blockers | `plan.rs` `safe`, `quote`, `describe_runtime` | OK; test with ANSI escape and newline in agent and runtime names |
| N6: fingerprint valid only for the build that printed it | `plan.rs` `SyncError::FingerprintMismatch` | OK, stated in the message |
| SQL | `fogon-sqlite/src/store.rs`, `migrations.rs` | OK: sea-query with bound values; new tables filtered by scope; workflow insert checks the project belongs to the scope |
| Secrets | whole diff | No token handling added; no secret in fixtures |

## Findings

All non-blocking. They are for the next sub-issues (FOGO-24, FOGO-25) unless stated.

- **S1 (FOGO-24):** `plan_detaches` plans a detach for every resource `project_repos` returns. AC8 ("a
  non-`github_repo` resource is never touched") therefore rests on the adapter returning only `github_repo`
  resources. Fix: the Multica adapter filters on the resource type, with a contract test that returns a
  non-`github_repo` resource and asserts it is not in the result.
- **S2 (FOGO-24/25, design R1):** the plan finds a removable registry URL by normalized comparison. Apply must remove
  only the entry whose URL equals the recorded one byte for byte. Otherwise, with a sync-added `…/a/b` and a
  hand-added `…/a/b.git` both present, a normalized removal also drops the hand-added entry.
- **S3 (FOGO-25, hardening):** an agent **create** line does not show the runtime it binds to. The first binding of a
  runtime is trust-on-first-use: any local daemon in the workspace that proposes `<Provider> (<machine>)` matches.
  Two matches block, but one wrong match is invisible in the plan. Fix: print `runtime: "<display name>" (daemon
  <id>)` on agent creates (and on the first binding of a runtime row).
- **S4 (FOGO-25):** `SyncChange.subject` is now read from the state as free text (`text`, not `read_name`). When runs
  are rendered, print it through `safe`/`quote`.
- **S5 (note):** the fingerprint is a 64-bit SipHash with fixed keys. It is a drift check between review and apply, not
  an authentication value: do not use it for anything that needs collision resistance.

## Reflection

The diff matches the approved design closely; every design-review note that applies to part A (N1, N2, N6, D1, R2,
R3) is implemented and tested. What remains for later gates is in the adapter and apply (S1, S2, S4) and one plan
visibility gap (S3). Next time: check that scanners are installed on this runtime before the run; this time I relied
on the CI logs of the same commit.
