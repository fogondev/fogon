# FOGO-24 security review (sync B: Multica adapter, contract 1.1.0)

- Pull request: #9 (`fogon/FOGO-24` → `develop`), head `2b13606`
- Threat model: `.fogon/reviews/FOGO-22-design.md` (approved round 2), `.fogon/specs/FOGO-22.md` "Security",
  open notes S1–S5 from `.fogon/reviews/FOGO-23-security.md`
- Verdict: **approved**, 0 blocking findings, 3 non-blocking

## Scanners

`semgrep`, `gitleaks` and `trivy` are not installed on this runtime. I used the CI `security` workflow of the same
head commit (run `47586721032`, `2b13606`), which runs the rulesets of the role procedure:

| Scanner | Command (CI) | Result |
| --- | --- | --- |
| semgrep | `semgrep scan --config p/default` | 405 rules on 147 files: **0 findings** (0 blocking) |
| gitleaks | `gitleaks` over git history | 78 commits scanned: **no leaks found** |
| trivy | `trivy fs .` (HIGH,CRITICAL) | **Clean** (no security findings detected) |

Dependencies: no new crate. `serde_json` (already approved) gains the `raw_value` feature in
`crates/fogon-multica/Cargo.toml`; `Cargo.lock` is unchanged. The feature adds no new code from outside the crate (AC23).
The feature does not build an image, so `trivy image` does not apply.

## Hand review against the threat model

| Control | Where | Result |
| --- | --- | --- |
| `Authorization` (sensitive) and `X-Workspace-Slug` on every authenticated request | `sync.rs` `call` | OK; test `every_request_is_authenticated_and_names_the_workspace` |
| No redirects followed (the token cannot be carried to another host) | `lib.rs` `redirect::Policy::none()` | OK; a 302 maps to `UnexpectedResponse` (tested) |
| Remote IDs in paths and bodies are canonical UUIDs, checked before any request, never echoed | `sync.rs` `uuid_text`, `fill`, `handler_json`, `create_agent`, `create_project` | OK; test sends `../admin` and near-UUIDs to every write and asserts zero requests |
| Body caps: 8 MiB lists, 1 MiB otherwise, enforced on `Content-Length` and while streaming | `lib.rs` `read_capped`, `sync.rs` `list`/`create` | OK; both limits tested |
| Bodies never copied into errors; errors name the path template, not the filled path | `sync.rs` `decode`, `call` | OK; `assert_clean` checks token and body on every error |
| Error mapping (404 on ID paths, 4xx write → `Rejected`, 401/403, 5xx/malformed) | `sync.rs` `call` | OK; a 404 on a list is not `NotFound` (tested) |
| Only contract fields sent; `update_agent` sends only owned fields that differ | `sync.rs` `update_agent` | OK; model, env, MCP and skills never sent (tested); unchanged agent sends nothing |
| R2 / N4: registry `PATCH` sends only `repos`, kept entries byte for byte | `sync.rs` `set_registry` | OK; byte-exact test with unknown nested fields; a non-object `raw` is refused before sending; added entries are built with `json!` (no string injection) |
| S1: `project_repos` returns only `github_repo` resources | `sync.rs` `project_repos` | OK; tested with a non-`github_repo` resource |
| Unknown workflow handler type | `sync.rs` `step_from` | OK: the marker never equals a rendered step, and it can never be sent because `handler_json` requires a UUID |
| Archived agents and projects are left out of the snapshot (no write to them) | `live_agents`, `live_projects` | OK |
| Secrets in code or fixtures | whole diff | Only the test token constant; `Debug` hides the token (tested) |

## Findings

All non-blocking.

- **S6 (hardening, FOGO-24/25):** `set_registry` gets the workspace ID from a second `GET /api/workspaces` (by slug)
  instead of the snapshot. This bends design note N2 ("every write targets an ID from this run's snapshot"). The risk
  is low: same token, same slug, and the ID is checked as a UUID. Fix: pass `LiveWorkspace.workspace_id` through the
  port (or keep it from `snapshot`), which also saves a request.
- **S7 (FOGO-25):** a runtime whose `daemon_id` is `null` becomes `daemon_id: ""` in `LiveRuntime`. The planner
  already blocks a mismatch against a bound row. Apply and `adopt runtime` must never bind a runtime row to an empty
  daemon ID, because a later runtime without a daemon would then match it. Fix: refuse to bind a runtime that has no
  daemon ID, and test it.
- **S2 (carried, FOGO-25):** the adapter writes exactly the `Keep`/`Add` list the core gives it. Removing only the
  byte-for-byte recorded registry entry (design R1) is therefore apply's job in FOGO-25.

S3, S4 and S5 from the FOGO-23 review stay open for FOGO-25, unchanged.

## Reflection

The adapter matches the contract and every adapter-side control in the design (R2, N4, S1, the UUID and cap rules)
has a contract test, including "nothing leaves the adapter" for bad IDs. Remaining risk is in apply (S2, S7) and
in one small departure from N2 (S6). Scanners are still missing on this runtime, so I used the CI logs of the same
commit again. That gap belongs in the CISO memory.
