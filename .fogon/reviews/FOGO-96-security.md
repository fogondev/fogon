# FOGO-96 security review (CISO)

## Pass 1: PR #111 at `470a06e`: **approved**

Inputs: the QA report (pass 3, approved, imported as `FOGO-96-qa.md`), `gh pr diff 111` (39 files, no new dependency, no
gate configuration touched), the design review passes 1 and 2 (`FOGO-96-design.md`), and the human's source readings of
Multica at `e1fe10d66` on the issue.

### Scanners (CI, head `470a06e`)

| Scanner | Run / job | Outcome |
| --- | --- | --- |
| semgrep (`p/default`) | 48008276373 / 147279705001 | pass |
| trivy | 48008276373 / 147279704649 | pass |
| gitleaks | 48008276373 / 147279704956 | **fail: false positive, accepted** |

gitleaks: the human's reading of run 47999020197 found one finding, `c65a9f1`
`crates/fogon-core/src/shared/domain/untrusted.rs:164`, rule `private-key`. I checked that line myself. It is the test
fixture `"a -----BEGIN PRIVATE KEY-----\nMIIB\nxyz\n-----END PRIVATE KEY----- b"`, a fake block with no key material.
PR #110 adds a `.gitleaksignore` with only that fingerprint. My guard does not let me read the job log of run
48008276373, so I rely on the human's reading that this is the only finding. #110 must merge, and `develop` must be
merged into this branch, before #111 merges. Then gitleaks must be green on the merge head. The other CI checks
(test, coverage, lint, deny, architecture) pass.

### Design findings, checked in the code

| Finding | Where | Verdict |
| --- | --- | --- |
| N9: `failure` scrubbed | `thread.rs:258-262`: `one_line(scrub(reason), 300)`, Chief of Staff messages only | ok |
| N1: `mat_` | `untrusted.rs:12-24` | ok |
| N2: fixed `card_error`, no echo | `card.rs:111-284`: every error is a static string or names a field; `option id repeats` names the id only after `is_id`. YAML failures are one `Unreadable`, mapped to `()` (`chat.rs:112`) | ok |
| N2 (pass 3): `order_up`/`approval` refused | `card.rs:121`; `other` messages get no card at all (`thread.rs:228`) | ok |
| YAML budget | `fogon-yaml/src/chat.rs:26` (bytes before parsing), `:36-48` (0 anchors and aliases, depth 8, 2,000 nodes, one document, duplicate keys rejected) | ok |
| N3 guard: the check | `guard.rs:35-46`: unsafe if any runtime owner is the user or unknown (G1), or any agent's runtime owner is | ok |
| N3 guard: fail closed | `daemon chat.rs:163-168` (`None` verdict → refused), `:538-542` (a failed read keeps the verdict), `:512` (no chat reads while refused), `:170-176` (each route checks it) | ok, see S1 |
| N3 reads (C1) | `/api/me` → `id`; `/api/runtimes` → `owner_id`; `/api/agents` → `runtime_id` (`fogon-multica chat.rs:277-299`); source cited by the human (`auth.go:498`, `runtime.go:42`, `:1244-1285`). Non-2xx is an error (`sync.rs:306-321`); over the cap is an error (`sync.rs:329-338`). The human's own runtimes are always visible to the human | ok |
| Creator check | `daemon chat.rs:276-281`: missing creator or another creator → `409`, nothing stored | ok |
| N4: logs | No `println`, `eprintln` or `tracing` added; errors carry no body (`fogon-multica chat.rs:144-178`). AC53b scans stderr | ok |
| N5 | `SESSIONS_CAP` 1 MiB (`fogon-multica chat.rs:23`) | ok |

### Bounds, checked line by line

| Spec bound | Line |
| --- | --- |
| Catch-up of at most 4 pages | `daemon chat.rs:30`, `:608` (at most 5 pages per poll) |
| `seen` 500, notices 200, issues notified 1,000, cursors 1,024 | `:35-38`, enforced at `:704-708`, `:491-493`, `:458-460`, `:311-315` |
| 2 s fast poll, 60 s after a nudge, otherwise the poll interval | `:31-34`, `:499`, `:525-531` |
| One `POST .../session` at a time | `:254` (one lock for the whole daemon, which is stricter than per project) |
| Read caps: 4 MiB, 1 MiB, 256 KiB, 8 MiB | `fogon-multica chat.rs:22-24`, `:303` |
| `limit` from 1 to 100, digits only; cursor pattern, table, project | `app.rs` `chat_messages`; `daemon chat.rs:320-340` |
| Request body exactly `{}` | `app.rs` `chat_create` |
| Session ids checked before they go into a path | `fogon-multica chat.rs:158-163`; message ids must be UUIDs (`:82`) |
| Behind token, `Host` and envelope checks | `app.rs:87-94` (the routes are added before the `envelope` layer) |

### Blocking findings

None.

### Non-blocking findings

- **S1. A stale "safe" verdict never expires.** `check_guard` keeps the last verdict when a read fails
  (`daemon chat.rs:540`). That was the approved design, but it means that once the chat is allowed, a guard read that
  fails for good leaves it allowed indefinitely. Examples: Multica down, or an agent list over its 8 MiB cap
  (instructions are up to 128 KB each, so about 64 agents). The agent list is only used to name the offender, yet its
  failure blocks the whole check. Fix: refuse with `UNCHECKED` after a few failed checks in a row (for example 3), and
  do not let a failed agent-list read block the verdict, which needs only `/api/me` and `/api/runtimes`.
- **S2. Is the guard's workspace scope enough?** The guard reads the runtimes of the fogon workspace only. Suppose an
  agent in **another** workspace runs on a runtime the human owns. Its `mat_` token acts as the human, and the human is
  a member of this workspace. If Multica does not tie a task token to its task's workspace, that agent could post into
  the session as the human. The source reading confirmed how a `mat_` token resolves to the runtime's owner
  (`middleware/auth.go:110-149`), not whether it is bound to a workspace. For the human: confirm that in the same
  code. If it is not bound, refuse whenever the token's user owns any runtime in any workspace (for example
  `GET /api/runtimes?owner=me` for each of the user's workspaces). Today D32 keeps every brigade runtime under its
  own account.
- **S3. Answers across pages (correctness, not security).** The spec keeps in-memory `cards` and `answers` (2,000
  each) so a card's `answer` does not depend on which pages were read. The daemon builds answers within one Multica
  page only (`thread.rs:188-198`, called per page at `daemon chat.rs:448` and `:650`). A card whose answer arrived
  after the page boundary shows as unanswered on the older page. No security effect: no map is left unbounded. It
  is a gap against AC55's wording that QA did not catch, for the human to weigh.
- **S4. Carry to FOGO-97 (CH2).** FOGO-97's description still says "`submission_id` is the `Idempotency-Key`".
  Revision 2 found that Multica requires a UUID and answers 409 when the same id comes with another payload, so CH2
  must create its own UUID and never forward the app's key. I will check this at FOGO-97's design review.
- **S5. Fixture hygiene.** Build PEM-like test fixtures from pieces (`concat!`) so gitleaks never needs another
  fingerprint (the human's note).

### What the human should know at The Pass

- No live scenario ran against the real Multica. The guard's reads and the chat shapes were checked against the
  source, and the tests run against the emulator.
- S2 is the open question on the N3 guard. Today it holds because of D32.
- Merge order: #110 (gitleaks), #113, then `develop` merged into this branch with gitleaks green.
