# FOGO-142 design review (CISO)

Spec: `.fogon/specs/FOGO-142.md` at `54ab8bc` (branch `fogon/FOGO-142`), plus the FOGO-59 subset amendment.
Result: **approved**. Zero blocking findings.

## Threat model

- **Asset:** eval fidelity. Gate roles are graded against `fogon-agent-cli-emulator`. If the emulator diverges from
  the real `multica` CLI, a role can pass an eval and then fail (or misbehave) in production. For a gate role, the
  sharpest case is the rejection counter (D19): a read of a missing counter must fail as it does for real, so the
  eval exercises the "missing means 0" path.
- **Inputs:** argv from the agent under evaluation (untrusted); the state file, which the agent influences through
  `metadata set`. No new input, file access, network, secret or dependency (`serde_json` is already used).
- **Trust boundary:** agent -> emulator stdout/stderr -> agent and eval harness. The harness grades effects from
  `state.json` and the `calls` log, not from stdout.

| threat | handling in spec | verdict |
|---|---|---|
| Crafted key puts escape/control sequences on stderr | Key is JSON-escaped (`serde_json::to_string`), AC 3 pins `a"b` | ok |
| Crafted value puts escape sequences on stdout through the table | Cells printed raw, as the real CLI does; value is the agent's own write, read back by the same agent | ok, see N1 |
| Missing-key failure mutates state or hides from the record | Logged in `calls` with `exit: 1`, `unsupported: false`; issues unchanged (AC 2) | ok |
| Emulator guesses behavior it does not model | Any `--output` other than json/table exits 97, logged unsupported (AC 10); `set --type` stays unsupported | ok |
| Typed view changes stored data or eval types | Typed view computed at output only; state format and `fogon-core` types unchanged | ok |
| Recorded eval cases silently change outcome | Spec states no scripted case calls `get`/`list`; developer to keep it true | ok |

## Scope changes proposed by the Architect

- **AC 4 and AC 9 (string `get` as JSON, typed `list --output json`):** accepted. Same two commands, same root
  cause, and they serve the issue's goal. DevOps reads `fogon_kind` through `get`, so the quoted-string divergence
  changes what a production role sees; leaving it would keep a known fidelity gap in a grading tool.
- **"Bump the emulator contract version" replaced by docs:** accepted. The agent CLI emulator has no versioned
  contract; bumping the state `version` would reject every existing case state, and adding a version would reach
  into `fogon-core` evals, a non-goal. The FOGO-59 subset list and the README record the behavior.

## Non-blocking findings

- **N1 (hardening, no change requested):** `list` without `--output` now prints values raw where FOGO-84 printed
  escaped JSON, so a value containing ANSI/OSC sequences reaches stdout unescaped. This matches the real CLI (the
  point of the issue) and the reader is the agent that wrote the value. If eval transcripts are ever rendered in a
  human terminal, sanitise at the renderer, not here.
- **N2 (accuracy):** the TYPE name `bool` is assumed, not observed. Mark it in the test (comment) so a later check
  against the real CLI can correct it; a wrong name only affects an eval that sets a bool, which no role does today.
- **N3 (dependency):** the work rests on FOGO-84 (PR #94). At security_review I will check the diff is rebased on
  the merged FOGO-84 and that the FOGO-84 test edits (AC 11) remove only the two assertions named.

## To check at security_review

- Missing-key path writes no `multica: ` prefix and still returns exit 1 through the normal call record (no second
  failure channel that skips `calls`).
- Key on stderr goes through `serde_json::to_string`, never `{key}` formatting.
- `--output` values other than json/table are unsupported (97) on both commands, and the parser still rejects
  unknown flags.
- AC 1 to 12 present as byte-exact binary tests.
