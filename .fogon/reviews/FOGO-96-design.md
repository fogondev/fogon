# FOGO-96 design review (CISO)

## Pass 2: head `ac656dc` (spec revision 2, `multica.yaml` 1.5.1): **approved, with one condition**

Reviewed `git diff b5e2057 ac656dc` for the spec and the three contracts, plus the human's source reading of
Multica at `e1fe10d66` on the issue. The Developer's `c65a9f1` (`scrub` and escapes) is code: I review it at
security_review.

### Pass-1 findings

| Finding | Where it is now | Verdict |
| --- | --- | --- |
| N1: `mat_` prefix | "`scrub`" rule 1; AC53b fixture; AC53c | fixed |
| N2: `card_error` from fixed strings, duplicate keys, byte check first | "Cards"; AC51 with a distinctive-string no-echo case | fixed |
| N3: `role: user` is the human only if no agent can post as the human | "The N3 guard", AC52b, decision 6; creator check on create | fixed in design, two reads unverified (condition C1), see G1 |
| N4: logs | "`ChatPort`" errors; AC53b and AC55b scan stderr | fixed |
| N5: `sessions()` cap | 1 MiB cap and a stated known limit in "Session" | accepted |

### The N3 guard

The source reading confirms the threat: chat routes accept agent traffic, the only check is `creator_id == user`, a
`mat_` token acts as its runtime's owner, and a posted message is stored as `role: user`. Today D32 (the brigade's own
Multica account) is what stops it. The guard makes that visible and fails closed:
- every workspace agent is checked, not only the CoS;
- no successful check yet, an agent without a runtime owner, or a runtime missing from the list: refused;
- a failure never lifts a refusal;
- the poller makes no chat reads while refused;
- a new session must have `creator_id` = the token's user.

That is the right shape. The residual risks the spec states are acceptable: up to one poll interval between checks,
and posts made during an unsafe window are shown after the chat resumes.

### Condition (must hold before the guard is coded; I check it at security_review)

- **C1. The guard's two reads are unverified.** `getCurrentUser` (`/api/me` → `{id}`) and `Runtime.owner_id` are
  assumptions with `x-fogon-verify`. The spec already says the Developer does not code them until they are
  confirmed. If Multica's source confirms both, or gives the same facts under other names, the Developer corrects
  `multica.yaml` and goes on. If either fact is not available, or the owner Multica uses for a `mat_` token is not
  the runtime field read here (for example, it comes from the daemon token's user), the guard changes in substance
  and the spec comes back to design_review. At security_review I need the source citation for both reads.

### Non-blocking findings (I check each one at security_review)

- **G1. Check runtimes, not visible agents.** `listAgents` returns "every visible agent" and leaves archived ones
  out. Multica already hides from a caller the sessions whose agent the caller cannot access, so a private agent
  of another member may also be missing from the human's agent list. An agent the list does not show is never
  checked, even when its runtime belongs to the human. The fact that matters is on the runtime: base the verdict
  on `listRuntimes`, unsafe when **any** runtime of the workspace has `owner_id` equal to the current user,
  whatever agents the list shows. Keep the agent name only to word the message, and fall back to the runtime's name.
  This is stricter, needs no agent visibility, and refuses a human-owned runtime before an agent is put on it. In
  every case, a read that is truncated, capped or partial is a failed check and never a pass. Add both to AC52b: a
  human-owned runtime with no visible agent refuses the chat; an over-cap runtime list keeps or sets the refusal.
- **G2. Mark posts from an unsafe window (hardening).** Multica sets `created_at`, so fogond knows the window in which
  it saw the setup as unsafe in this run. It could show `user` messages created in that window as `other` instead
  of `human`. This is optional: the spec states the residual risk, and the window is lost on restart.

### Decisions in revision 2

- Decision 6 (every agent, fail closed): accepted, with G1 making it stricter still.
- CH2 note (fogond generates its own UUID `submission_id` and never forwards the app's key): accepted. I check it
  at FOGO-97's design review.
- `limit` maximum lowered to 100 to match Multica: accepted. No daemon serves the route yet.

### Scanners

Not applicable at design review.

## Pass 1: head `86d30e9` (`fogon/FOGO-96`): **approved**

Reviewed `git diff origin/develop...86d30e9`: `.fogon/specs/FOGO-96.md` (new), `fogond.yaml` 1.2.0, `multica.yaml`
1.5.0, `multica-emulator.yaml` 1.4.0 and the FOGO-85 spec edits. No ADR, no new dependency. Checked against FOGO-85's
design review passes 1 to 4 (N2 and N9 are the notes aimed at CH1) and the existing `fogon-yaml` reader.

### Threat model

Assets: the Multica token (the human's), runtime secrets that can reach `failure_reason` (provider keys, `ghp_`,
the task token `mat_` of D66, private keys, paths), the integrity of what the human sees as "from the CoS", "from
fogond" and "answered".

| Input / boundary | Threat | Control in the spec | Verdict |
| --- | --- | --- | --- |
| `failure_reason` (Multica runtime, untrusted) | Secrets or paths on the human's screen and in events | `one_line(scrub(x), 300)`, scrub first; exact token-run and `-----BEGIN` rules; AC53b end to end (responses and events), AC53c property test | ok (N9 carried), see N1 |
| Message `content` (agent text) | Bidi or hidden characters, huge text, UI spoofing | `multi_line` escape (Cf and controls as `<U+XXXX>`), cut 8,000; app renders raw HTML disabled (FOGO-85 N3) | ok |
| Card header (agent YAML) | Parser bombs, aliases, type confusion, fake `order_up`/`approval` | `fogon-yaml` with a 16 KiB, depth-8, 2,000-node, no-alias budget; schema validation in core with `additionalProperties: false`; `order_up`/`approval` refused (N2); invalid card shown as text | ok (N2 carried), see N2 |
| `card_error` | Echoing agent text into a "system" line | One line naming the problem, no value | ok, see N2 |
| Author of a message | A role other than the CoS, or an agent, posing as CoS, human or fogond | Author from the session's agent id and the message role only; `fogond` never derived from a message; `other` has no card, chips or failure | ok, see N3 |
| Human message header | Forged answer routing | Only `reply_to` and `choice`, both pattern-checked; answer goes to the nearest earlier card with that id | ok |
| Quick actions | Chip as a command | Escaped, 1–80 characters, at most 6, only on the newest CoS message; CH2 sends a chip only as the human's text after fogond's header (FOGO-85 pass 3, AC57) | ok |
| `cursor`, `limit` from the app | Injection, cross-project or cross-run reads, leaking Multica's cursor | Pattern, then a lookup in a per-run, per-project table; Multica's token never leaves fogond | ok |
| Upstream load and memory | Unbounded polling, maps, catch-up | 2 s only while thinking or 60 s after a nudge; catch-up at most 4 pages; `seen` 500, cards/answers 2,000, notices 200, issue-key set 1,000, cursors 1,024; reads capped (4 MiB page, 256 KiB others) | ok, see N5 |
| `POST .../session` | Duplicate sessions, partial writes | Serialized per project, body exactly `{}`, nothing stored on a Multica failure | ok |
| Multica token | In a response, event, cursor or log | Stays in `fogon-multica`; AC55b checks responses and events | ok, see N4 |

### Decisions the Architect asked about

1. Newest-first paging: accepted. No security effect; cursors stay fogond's own.
2. A repeated card id is not an error: accepted. Both cards come from the same CoS agent, so a repeat cannot take an
   answer from another author's card; fogond's own answers (CH2) are routed by message id (`in_reply_to`) and
   `chat_answers` is keyed by message id. `approval` cards are fogond's and never parsed from a message.
3. `scrub` built in CH1 and reused by C5 unchanged: accepted (N1 applies to the shared function).
4. `chat.quick_actions` event: accepted. Its schema has the same limits as the chips of `ChatMessage`.
5. YAML read in `fogon-yaml`, validation in core: accepted (D42, ADR 0003).
6. `text` not scrubbed: accepted. It is the CoS's own answer to the human, shown only on the human's local screen, the
   same as issue comments today. Residual risk, stated in the spec: a secret the CoS quotes in its answer is shown.

### Blocking findings

None.

### Non-blocking findings (I check each one at security_review)

- **N1. `scrub` prefixes miss Multica's task token.** D66: a run's `MULTICA_TOKEN` is a temporary `mat_` token, and
  runtime stderr is exactly where it can surface. The 24-character rule probably catches it, but the prefix list is
  the explicit control. Add `mat_` and any other token prefix Multica issues at `e1fe10d66` (the Developer checks the
  source while confirming `x-fogon-verify`). AC53b's fixture uses a `mat_` token next to the `mul_` one, and AC53c
  covers each prefix.
- **N2. Error strings from the header reader.** `fogon-yaml`'s current messages quote the key (`duplicate key "x"`),
  and serde's unknown-field errors name the field. `card_error` must be built from a fixed set of strings in core,
  never from the reader's or serde's message. `option id repeats: x` may name `x` only after `x` matched
  `[a-z0-9-]{1,40}`. The new header reader keeps `DuplicateKeyPolicy::Error`, sets anchors and aliases to 0, and
  checks the 16 KiB on bytes before the parser runs. Add to AC51: a card with a duplicate key gives `card_error`, and
  a `card_error` for an unknown key or a duplicate key does not contain that key.
- **N3. "`role: user` is the human" rests on Multica.** The spec maps `role: user` to `human` because the session is
  owned by the token's user. While confirming `x-fogon-verify`, the Developer also confirms in `chat.go` at
  `e1fe10d66` that only the session's owner can add a `user` message to it, and that an agent's task token (`mat_`)
  cannot post into a member's session. If an agent can, stop and ask: a forged `user` message would show a human
  answer the human never gave. Today no role's allow-list has a chat send command (`roles/chief-of-staff/ROLE.md`).
- **N4. Logs.** "Nothing here logs a message body" should also cover `failure_reason`, card headers and upstream
  error bodies: poller and adapter errors log the error kind and status only. Extend AC55b's token check to the
  daemon's stderr in the CH1 tests, with the AC53b fixture secrets.
- **N5. `sessions()` cap.** With a 256 KiB cap, a human with many chat sessions makes `sessions()` fail at every
  interval, so a gone session is never noticed (the failure keeps the last state). Not a leak; read the list paged
  or check the stored session by id, or count it as a known limit in the spec.

### What I will check at security_review

For each bound in the spec I will find the line that enforces it, not only the test: the 16 KiB check before parsing,
the four catch-up pages, the five in-memory caps and the cursor table, the read caps, the 2 s / 60 s cadence, the
per-project lock on `POST .../session`, `order_up` once per issue per run, and scrub before escape before cut.
I will also check N1 to N4 in the diff and in `multica.yaml`'s corrections.

### Scanners

Not applicable at design review.
