# FOGO-25 security review (sync C: apply, adopt/forget, CLI)

## Round 2 (head `ba588c1`, report commit `f37fd2d`): approved

**Verdict: approved.** No blocking findings. The round-1 review is kept below for the record.

| Round-1 finding | Resolution | Status |
| --- | --- | --- |
| B1 (blocking) | `planner.rs` `plan_registry` plans a removal only when a live entry is byte-equal to the recorded `registry_repos.url`. `apply.rs` `registry_remove` drops only byte-equal entries, with no normalization on the delete path. Tests `b1_a_variant_someone_else_added_is_never_planned_for_removal` and `b1_removal_drops_only_the_entry_that_is_byte_equal` cover both round-1 cases | Closed |
| N9 | The `--apply` value goes through `safe` in `FingerprintMismatch` | Closed |
| N7, N8 | Not done, which is acceptable for non-blocking items. Carry them to a follow-up issue | Open (non-blocking) |
| N10 | No change needed | Closed |

Scanners on `ba588c1` (CI `security` run `47590781898`; still not installed on this runtime): semgrep 405 rules on 155
files, **0 findings**; gitleaks 83 commits, **no leaks found**; trivy `fs .`, `Cargo.lock` **0 vulnerabilities**. The
fix adds no dependency. `f37fd2d` only changes the integration report.

Residual notes:
- When only a variant is live, the sync-added state row is kept and is never planned for removal. That is safe: it
  only ever affects local state, and `fogon forget repo` releases it.
- The second B1 test asserts URLs and does not compare the kept entry's raw bytes. Byte-exact preservation of kept
  entries is already covered by the FOGO-24 adapter test and the CLI test "registry entries come back as received".

---

## Round 1 (head `cefc3b5`): rejected

- Pull request: #10 (`fogon/FOGO-25` → `develop`), head `cefc3b5`
- Threat model: `.fogon/reviews/FOGO-22-design.md` (approved round 2), `.fogon/specs/FOGO-22.md` "Security",
  open notes from `.fogon/reviews/FOGO-23-security.md` (S2–S5) and `.fogon/reviews/FOGO-24-security.md` (S6, S7)
- Verdict: **rejected**, 1 blocking finding (B1), 4 non-blocking. Rejection 1 of 3 at this gate.

## Scanners

`semgrep`, `gitleaks` and `trivy` are still not installed on this runtime (command not found). I used the CI
`security` workflow of the same head commit (run `47590432428`, `cefc3b5`, read with `gh run view --log`):

| Scanner | Command (CI) | Result |
| --- | --- | --- |
| semgrep | `semgrep scan --config p/default` | 405 rules on 154 files: **0 findings** (0 blocking) |
| gitleaks | `gitleaks` over git history | 81 commits scanned: **no leaks found** |
| trivy | `trivy fs .` (vuln, secret, misconfig) | `Cargo.lock`: **0 vulnerabilities**, clean |

Dependencies: no new third-party crate (AC23). `fogon-cli` gains the workspace crate `fogon-sqlite` and `serde_json`
as a dev-dependency only. No image is built, so `trivy image` does not apply.

## Hand review against the threat model

| Control | Where | Result |
| --- | --- | --- |
| Refusals send no write: blockers, fingerprint mismatch, deletes without `--confirm-deletes` are all checked before the first call | `apply.rs` `apply_sync` | OK |
| N3: a 404 counts as done only for step-6 calls (detach, archive project, archive agent) | `apply.rs` `gone` | OK; updates and creates surface `NotFound` |
| N2: updates and archives target IDs from this run's snapshot (planner) or created in this apply | `apply.rs` `agent`, `workflow`, `update_project` | OK |
| Decision 4: one state write right after each remote call; `SyncRun` Succeeded/Partial/Failed | `apply.rs` `Applier::run`, `apply_sync` | OK; known gap (orphan workflow when a project create fails) is reported with the workflow ID quoted |
| N6: adopt/forget arguments validated before any read (UUID, name, repo URL rules) | `adopt.rs` `AdoptTarget::parse`, `ForgetTarget::parse`; `main.rs` | OK |
| Adopt and forget write only local state | `adopt.rs` | OK; no write method of the orchestrator is called |
| AC24 / N1: `adopt runtime` needs a live **local** runtime of that daemon whose daemon-proposed `name` ends with ` (<machine>)`; both sides printed through `describe_runtime` | `adopt.rs` `adopt_runtime` | OK |
| S7: never bind a runtime row to an empty daemon ID | `apply.rs` `ensure_runtime` → `RemoteId::new` | OK: `RemoteId::new` rejects empty text, and `ensure_runtime` runs before the agent create, so nothing is written remotely. `adopt runtime` requires a UUID |
| S4: run subjects printed through `safe` | `apply.rs` `ApplyReport::render` | OK |
| R3 / AC7: Multica text quoted in output (adopted names, runtimes, orphan workflow) | `adopt.rs`, `apply.rs` | OK |
| T2: destination printed before any request | `fogon-cli/src/sync.rs` (`contacting <destination>`) | OK (not printed for `forget`, which contacts nothing) |
| T1 / AC21: token never shown | `config.rs` `describe`; CLI tests check stdout, stderr and the state file | OK |
| **R1 / S2: registry removal drops only the entry sync recorded, byte for byte** | `apply.rs` `registry_remove`; `planner.rs` `plan_registry` | **Not met (B1)** |

## Findings

### B1 (blocking): registry removal also drops entries that someone else added

- **Where:** `crates/fogon-core/src/factory/application/apply.rs:351-361` (`registry_remove` filters out every live
  entry whose **normalized** URL equals a removal), with `crates/fogon-core/src/factory/application/planner.rs:568-572`
  (`plan_registry` plans the removal when any live entry **normalizes** to the recorded URL).
- **Impact:** the spec says "URLs already present, or added by someone else, are never removed" ("Registry"). Design
  review R1 and FOGO-23 review S2 asked apply for an exact match on the stored URL. Two cases break it:
  1. Sync added `https://github.com/a/b` (recorded). Later a human attaches `https://github.com/a/b.git` by hand. When
     the repo leaves `factory.yaml`, the plan shows one line (`- remove registry repo https://github.com/a/b`), and
     `--apply … --confirm-deletes` sends a registry list without **both** entries. The hand-added one is lost without
     ever being shown to the human.
  2. The sync-added entry was already removed by hand, and someone added `…/b.git` (or `HTTPS://GitHub.com/a/b/`).
     The planner still plans the removal because a normalized match exists, and apply deletes the other person's entry.

  Agents depend on the registry for `multica repo checkout`, so this breaks the brigade's runs on a repo the human
  never chose to remove. That is a silent destructive step, which is exactly the class of risk the issue rules out.
- **Fix expected:**
  - `registry_remove`: drop only live entries whose `url` is **byte-equal** to the recorded `registry_repos.url`
    (`entry.url == *url`). No normalization on the removal path.
  - `plan_registry`: plan a removal only when the live registry has an entry byte-equal to the recorded URL. If only a
    normalized variant is present, plan nothing (optionally a warning) and leave the state row to `forget repo`.
  - Tests (core and, if cheap, the CLI simulation): with a recorded `…/a/b` and live `…/a/b` + `…/a/b.git`, apply
    sends `…/a/b.git` back as received and removes only `…/a/b`; with live `…/a/b.git` only, the plan has no removal.

### N7 (non-blocking, carried from S3): agent create lines do not show the runtime they bind to

The first binding of a runtime row is still trust-on-first-use and invisible in the plan. Print
`runtime: "<display name>" (daemon <id>)` on agent creates and first bindings. Not required by an AC.

### N8 (non-blocking, carried from S6): registry write gets the workspace ID from a second request

The adapter is unchanged in this PR. Apply now calls `snapshot()` again before each registry write, which is fine,
but the workspace ID for `PATCH` still comes from a separate lookup. Pass `LiveWorkspace.workspace_id` through.

### N9 (non-blocking): the `--apply` argument is echoed raw on a fingerprint mismatch

`SyncError::FingerprintMismatch` prints `expected` as given. It is the user's own argument, so the risk is low; run
it through `safe`, or reject anything that is not 16 lowercase hex digits before loading anything.

### N10 (non-blocking): `forget repo` matches by normalized URL

`forget_repo` finds the state row by normalized comparison. It only touches local state, so it is safe. With B1
fixed it is still consistent (the human names the repo; the matching row is released). Noted for awareness only.

S5 (fingerprint is a drift check, not an authentication value) remains true: it is used only for that.

## Reflection

Apply, adopt and forget follow the design closely. The refusal order, N2, N3, S4 and S7 are correct, and every
Multica string I traced goes through the quoting helper. The one miss is the item that the design review and the
FOGO-23 review both handed to this part: the "exact recorded URL" rule for registry removal. The normalized
comparison from the planner was reused on the delete path. Next time I will look for normalization on every delete
path first. Scanners are still not installed on this runtime, so I used the CI logs of the same commit again.
