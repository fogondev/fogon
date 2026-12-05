# FOGO-22 design review (CISO): `fogon sync`

## Round 2 (spec at `59b1151`): approved

**Verdict: approved.** No blocking findings. Every round-1 finding is resolved in the spec and backed by an AC. The
round-1 review is kept below for the record.

| Round-1 finding | Resolution in revision 2 | Status |
| --- | --- | --- |
| D1 (blocking) | A repo detach is a delete. It has its own DELETES line, counts for `--confirm-deletes`, runs only in step 6, and appears in decision 5's table. Repo URL comparison is defined: scheme and host lower-cased, one trailing `/` then one `.git` dropped, path case kept. AC7, AC16 and AC18 are extended (the adopted-project variant is refused without the flag); AC26 is new. | Closed |
| N1 | Matching uses the daemon-proposed `name` only. A bound runtime that resolves to another daemon is a blocker, accepted only through `fogon adopt runtime` (local state; the daemon must be a live local runtime on that machine). The plan prints display names and daemons on both sides. AC24 | Closed |
| N2 | Decision 2 states the rule. A row whose ID is not in the snapshot is planned as a create, never written to. AC25 | Closed |
| N3 | A 404 counts as done only for the step-6 delete calls. Any other 404 stops apply with `NotFound`. AC20 | Closed |
| N4 | Kept registry entries are sent back as the exact JSON objects received (`raw`, opaque to the core). A removal line shows `added by fogon sync on <date>` (`registry_repos.added_at`). AC11 and the contract are updated | Closed |
| N5 | Reworded to the real controls: the guard's per-role command allow list, and the token only in the human's environment | Closed |
| N6 | Multica text is quoted in every message, including blockers and errors (AC7). Adopt/forget arguments are validated before any read or call (AC18). The CLI says a fingerprint is valid only for the build that printed it | Closed (implementation checked at `security_review`) |

Checked and accepted in revision 2:

- **`adopt runtime` is a new trust step.** It writes only local state and needs a live local runtime whose
  daemon-proposed name names the machine. The human chooses to accept the new daemon after the blocker names both
  sides. A rogue daemon that proposes the same name gives two matches, which is still a blocker. Accepted.
- **URL normalization does not widen what is removed.** It only decides "same repo" for comparison; live values are
  never rewritten, and new values are written exactly as in `factory.yaml`. Accepted, with R1 below.
- **Still no new production dependency, no gate change, no ADR needed.** The adoption strategy writes only local
  state and `forget` undoes it, so it is not a hard-to-reverse D39 decision.

Non-blocking notes for the implementation, to be checked at `security_review`:

- **R1.** Registry removal must drop only the entry sync added: an exact match on the URL stored in `registry_repos`,
  not every entry that normalizes the same. If the human also attached `…/b.git` by hand after sync added `…/b`, the
  hand-added entry must survive. The same goes for detach: it targets resource IDs, one line per resource.
- **R2.** `raw` registry entries: the core must not be able to build or edit a `raw` value. The adapter must send it
  back without parsing and re-serializing in a way that changes it. AC11 checks fields and order; a byte-level check
  is better if the HTTP simulation allows it.
- **R3.** The `runtime` line in the plan and the runtime blocker print Multica-supplied display names, so they go
  through the quoting helper too (AC7 covers names; make sure runtimes are among them).
- **R4.** At `security_review` I will run `semgrep`, `gitleaks` and `trivy` per sub-issue PR, and check AC10, AC11,
  AC12 and AC21 on the raw requests recorded by the HTTP simulation.

---

## Round 1 (spec at `99b2da9`): rejected

Gate: `design_review`. Read: `.fogon/specs/FOGO-22.md` and `.fogon/contracts/multica.yaml` 1.1.0 at `99b2da9` on
`fogon/FOGO-22`, the issue, the Architect's handoff, and earlier reviews (FOGO-17 F1/N2/N4, FOGO-19, FOGO-21).

**Verdict: rejected.** One blocking finding (D1). The spec removes `github_repo` resources from a managed project as
an *update*, so it skips the delete confirmation. The issue makes that confirmation non-negotiable. The fix is a small
change to the spec. Everything else is sound: ownership by state row, the collision blocker that also covers a crash
mid-apply, adopt/forget that write only local state, archives instead of deletes, the embedded pack, owned-field-only
updates, and the fingerprint (correctly described as a guard against mistakes, not a security control). N1–N6 are
hardening. N1 and N2 should go into this revision while the spec is open anyway.

## Threat model

| Asset / input | Trust | Notes |
| --- | --- | --- |
| Multica token (`orchestrator.token`) | secret | full account access (D32); goes only in `Authorization` |
| Destination (`orchestrator.url`) in `factory.yaml` | user | still chooses where the token goes (FOGO-17 F1, accepted); printed first and part of the fingerprint |
| `factory.yaml` content (names, URLs, personality) | user / semi-trusted | personality is prompt content; URLs reach `git` on agent machines |
| Embedded pack (`ROLE.md`, `brigade.json`) | build-trusted | compiled in (D46); a branch edit to `roles/` cannot change the running brigade |
| Local state file | user | decides what is "managed"; tampering needs the user's own permissions (FOGO-19/21) |
| Multica responses | **untrusted** | size-capped, typed, unknown fields ignored, IDs in paths must be UUIDs, printed only through quoting |
| Agents' `custom_env` / `mcp_config` | secret (in Multica) | never read or sent by sync |
| Unmanaged workspace entities, other workspaces | asset | must never be changed |
| Project repo resources, registry | asset | agents' `multica repo checkout` depends on them |
| Runtime binding (`runtime_id`) | asset | decides which machine's daemon runs the agent and receives its `custom_env` |

| # | Threat | Spec control | Assessment |
| --- | --- | --- | --- |
| T1 | Token leaks (output, errors, state, `Debug`) | sensitive header, bodies never copied into errors, AC12, AC21 | OK |
| T2 | Token sent to a host the human did not mean | destination printed; fingerprint binds it | OK (FOGO-17 F1 accepted residual) |
| T3 | Sync changes or deletes unmanaged entities | ownership by state row; collision blocker; AC8 | OK for agents/projects/workflows/registry. **Not OK for repo resources of an adopted project (D1)** |
| T4 | Destructive change without explicit confirmation | `--confirm-deletes`; archive, not delete | **Gap: resource removal (D1)** |
| T5 | Duplicate or orphaned entities after a crash | one change per state write; collision blocker → adopt; AC17 | OK |
| T6 | Writes to another workspace | `X-Workspace-Slug`; scope includes workspace | OK; see N3 to make it explicit |
| T7 | Path injection with crafted IDs | UUID check before any request (AC12) | OK |
| T8 | Oversized or hostile responses | 8 MiB / 1 MiB caps (AC13), typed parsing, quoting helper | OK |
| T9 | Agent bound to the wrong machine (gets its `custom_env` secrets) | runtime match by display-name suffix; >1 match is a blocker | **Weak (N1)** |
| T10 | Prompt injection through `personality` / rendered placeholders | own heading; URLs restricted; pack from build | OK, accepted (owner writes it for their own agents) |
| T11 | Registry read-modify-write race | none; accepted in the spec | Accepted (low impact, recoverable). See N4 for field loss |
| T12 | Brigade agent reconfigures its own brigade | embedded pack; "agents have no admin token" | Pack control OK; the token claim is wrong (N5) |
| T13 | Plan/apply drift | fingerprint over full desired values + scope | OK (not a security control, as stated) |
| T14 | New dependencies / gate changes | none (AC23) | OK |

## Findings

### D1 (blocking): removing a project's `github_repo` resources skips delete confirmation

- **Where:** spec "Plan", paragraph "What is a delete" ("shown as an update of the project, field `repos`, not as a
  delete"); "Desired state" → Project ("removes `github_repo` resources not in the list"); "Apply order" item 5
  ("resource adds and removes"); contract `DELETE /api/projects/{id}/resources/{resourceId}`.
- **Issue:** the issue's safety list says deletes are shown separately and need explicit confirmation. A resource
  removal is a remote `DELETE`. In the spec it is an ordinary update, applied with `--apply <fp>` alone. It hits
  adoption hardest: the hand-made `fogon` project has resources a human attached. After `fogon adopt project fogon`, any
  difference between them and `projects[].repos` (one URL missing, or written differently, for example a trailing `.git`
  or different case) produces a plan that detaches the repo with no `--confirm-deletes`. Agents use those resources for
  `multica repo checkout`, so the brigade's next runs fail or check out the wrong thing. The change can be undone,
  but this is exactly the "silent destructive step" the issue rules out. It also goes against the spec's own rule
  that registry URLs are removed only when sync added them, because resources get no such protection.
- **Fix expected (spec text + ACs):**
  - Plan every `github_repo` resource removal as a **Delete** (`- detach repo <url> from project <p>`) in the DELETES
    section, counted in `the plan deletes N entities`, so it needs `--confirm-deletes`. It runs in step 6 of "Apply
    order". Additions stay in the project update.
  - State how URLs are compared (exact bytes, or a stated normalization) so that a cosmetic difference does not plan a
    detach plus an add.
  - AC7 / AC16: a plan with a resource removal shows it under DELETES. `--apply` without `--confirm-deletes` sends no
    write. AC18: adopting a project whose resources differ from `factory.yaml` gives a plan whose removals are deletes.

### N1 (non-blocking, recommended in this round): runtime matching can move an agent and its secrets to another machine

- **Where:** "Desired state" → Runtimes; "Data model" (runtime row stores `daemon_id`).
- **Issue:** the runtime is found by the display-name suffix ` (<machine>)`, and `custom_name` overrides the display
  name. `custom_name` is a free label that a human sets in Multica. If a runtime on another daemon is renamed to end
  with ` (fogon-mac-mini)` and the real one is renamed or removed, the only match is the wrong machine. The update plan
  then shows `runtime_id: <uuid> → <uuid>`, which a person cannot judge. Applying it moves the agent, and the custom
  environment that Multica hands to that machine's daemon (`CLAUDE_CODE_OAUTH_TOKEN`, D32) goes with it. More than one
  match is already a blocker, which covers the plain collision.
- **Suggested fix:** when the runtime row already holds a `daemon_id`, the plan requires the match to have that
  `daemon_id`. A different one is a blocker: `runtime <R> now resolves to another machine (daemon <old> → <new>); run
  'fogon forget runtime …' to accept`, or an equivalent explicit step. Print `runtime_id` changes with the display
  name and daemon of both sides, never bare UUIDs. Consider matching on `name` (proposed by the daemon) before
  `custom_name`.

### N2 (non-blocking, recommended in this round): say that every write targets an ID from this run's snapshot

- The spec implies it: a tracked ID that is missing from the snapshot is planned as a create, and adopt checks that
  the ID is live. But it never says it as a rule. Add: "every update, archive or resource call targets a remote ID
  present in this run's `snapshot()` (which is workspace-scoped) or created earlier in the same apply". Add an AC: a
  state row holding the ID of an entity of another workspace is never written to. Then T6 does not depend on how
  Multica checks `X-Workspace-Slug` on ID paths.

### N3 (non-blocking): delete 404 handling

- "A delete whose target is already gone (404) counts as done". Fine for archives of IDs that were in the snapshot.
  Make sure the 404 rule applies only to the archive and detach calls of step 6, never to updates. An update that gets
  a 404 must stop as `NotFound`, not count as done.

### N4 (non-blocking): the registry rewrite must not drop per-entry fields

- `RegistryRepo` is `additionalProperties: true` on read, but the contract also says the adapter never sends an
  unlisted field. When the list is rewritten, any per-entry field Multica adds later (or has today besides `url` and
  `description`) would be lost for repos sync does not own. Either send every existing entry back byte for byte (as the
  received JSON object), or state that only `url` and `description` exist in v0.11.1 and pin it in the HTTP
  simulation. Also: a URL that sync added and someone else later wants is still removed when no longer desired. That is
  acceptable, but say so in the plan line (`added by fogon sync on <date>`).

### N5 (non-blocking): correct the "agents have no Multica admin token" claim

- "Security → Blast radius" says the brigade cannot run sync because agents have no admin token. The agents' daemon
  runs with a Multica account, and agents already call `multica` with it. Whether that account is a workspace admin
  is a deployment fact, not a design guarantee. Sync gives an agent no capability it does not already have through
  `multica`. The real controls are the per-role command allow list of the guard (a role
  must not get `fogon` in its `commands`) and the fact that `orchestrator.token` lives only in the human's `factory.yaml`. Reword it so a future
  reader does not rely on a false premise.

### N6 (non-blocking, implementation, check at `security_review`)

- The quoting helper (FOGO-17 N2) must also cover Multica-supplied names in blocker messages (collision, candidate
  runtime names), not just plan lines, so that terminal control sequences from a hostile name cannot reach stderr.
- `adopt`/`forget` arguments: validate `<remote-id>` as a UUID before the snapshot call, and `<name-or-url>` with the
  same rules as `factory.yaml`.
- `std::hash::DefaultHasher`: fine as stated (same build only). The CLI must not suggest that a fingerprint stays
  valid across upgrades.

## Acceptance criteria check

Security-relevant ACs are present: AC8 (unmanaged untouched), AC10/AC11 (only owned fields sent), AC12/AC13 (errors,
UUIDs, caps), AC15/AC16 (refusals send no write), AC17 (crash consistency), AC18 (adopt writes nothing remote), AC19
(unmanaged fields survive), AC21 (token never shown). Missing: resource removal as a delete (D1). Suggested: a
runtime daemon change (N1) and writes only to snapshot IDs (N2).

## Residual risk after D1 is fixed

Low. What is left: `factory.yaml` still chooses where the token goes (FOGO-17 F1, accepted); the registry race
(accepted, recoverable); and N1 if it is not taken, which needs someone who can rename runtimes in the human's
workspace.
