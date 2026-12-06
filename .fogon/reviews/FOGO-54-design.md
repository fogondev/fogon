# FOGO-54 design review (CISO), round 1

Spec: `.fogon/specs/FOGO-54.md` (revision 1) at `43730da` on `fogon/FOGO-54`. Contract `.fogon/contracts/multica.yaml`
1.2.1, unchanged. No ADR (no new production dependency, no hard-to-reverse choice). Sub-issues FOGO-55 (A), FOGO-56
(B), FOGO-57 (C).

**Verdict: approved (0 blocking, 5 non-blocking).** The non-blocking findings are hardening for FOGO-57 (and one for
FOGO-56); the Developer should fold them in, and `security_review` will check how each was handled.

## Threat model

- **What it is**: `fogon doctor` gains (A) read-only runtime lines from `GET /api/runtimes` compared with the state,
  and (C) opt-in host probes (`--host <runtime>`) that spawn the `claude` found in `PATH`: `--version` and
  `auth status` once per role with `CLAUDE_CONFIG_DIR` set. (B) is a dev-only emulator binary, never shipped.
- **Assets**: the Multica API token Fogón holds (`MULTICA_API_TOKEN`, from `factory.yaml`'s reference); the agents'
  Claude credential (`CLAUDE_CODE_OAUTH_TOKEN`, role config dirs); the state file; the human's terminal; the live
  runtime on the Mac mini (must not change); the public PR demo output.
- **Inputs and trust**: `factory.yaml` (trusted by the human); state file (local, opened read-only); Multica's
  runtime list (untrusted, validated by the existing adapter, printed through `quote`/`safe`); `--host`/`--dir`
  (local user); output and exit code of the `claude` on `PATH` (untrusted text, decision 7); the emulator script
  (developer-authored, test only).
- **Trust boundaries**: Fogón → Multica (unchanged, GET only, AC 9); Fogón → child processes on the host (new);
  child output → human terminal (new).
- **Abuse cases considered**:
  - Shell/argument injection into the probe: argument vector, no shell, fixed constant args; role ids come from the
    fixed pack list, not from free text. Handled.
  - Terminal escape injection from a malicious or broken `claude` or from Multica display names: decision 7
    sanitizer, existing `quote`/`safe`, `Check.name` through the sanitizer; AC 22. Handled (see D3 for `Cf`).
  - Hang / resource exhaustion from the child: 10 s timeout with kill and reap, 64 KiB cap with drain, null stdin,
    sequential probes; AC 21–22. Handled for the direct child (see D2 for descendants).
  - Credential exposure: Fogón never reads the Claude token; the emulator logs only `oauth_token_set` (AC 14 with a
    canary value). Handled for the Claude token (see D1 for the Multica token).
  - Tokens spent / account actions: no prompt, `/login` or `setup-token`; AC 18 asserts only `--version` and
    `auth status` were invoked. Handled.
  - Side effects on the live runtime or the state: state opened read-only without create (AC 2), no Multica write
    (AC 9), role dirs checked with `symlink_metadata` and never followed (AC 20). Handled (see D4 on the child itself).
  - Usage errors before any side effect: unknown or non-host `--host` → exit 2 with no request and no spawn (AC 23).
    Handled.
  - Emulator shipped or abused in production: own crate, never a normal dependency (AC 16), no network, writes only
    to an absolute `log`, `sleep_ms` bounded, `deny_unknown_fields`. Handled.
  - False "logged in": exit 0 of `auth status` with a revoked token, or an `auth status` that exits 0 while logged
    out. The first is a documented residual; the second is covered by the x-fogon-verify item. Accepted.
- **Acceptance criteria**: AC 2, 5, 9 (no writes, no requests when not needed), 14 (token canary), 18 (only allowed
  invocations, per-role config dir), 20 (symlink), 21–22 (timeout, sanitizing, 1 MiB), 23 (usage error before side
  effects), 24 (no codex spawn) and 16/25 (dependency boundaries) cover the security-relevant behavior.

## Blocking findings

None.

## Non-blocking findings

### D1: do not pass Fogón's own Multica token to the probed `claude`

- **Where**: spec decision 6 › "Environment"; "Security" › "Secrets".
- **Issue**: the child "simply inherits the process environment". To run Part A, doctor's environment holds the
  Multica token referenced by `orchestrator.token` (for example `MULTICA_API_TOKEN`), which may be the human's
  personal token, broader than anything an agent has. It then flows into whatever `claude` is first in `PATH`, which
  does not need it. The spec's claim "no token is ... sent" holds for the Claude token, not for this one.
- **Fix**: remove from the probe's environment the variable(s) named by `orchestrator.token` (or every `MULTICA_*`
  and `FOGON_*` variable; none is needed by `claude auth status`), keep everything else so the probe still sees what
  an agent sees. One test in AC 18's style: set the token variable to a canary, assert the emulator saw it unset
  (add an `unset` rule or log only `multica_token_set: false`).

### D2: the timeout must hold even when the child leaves descendants holding the pipes

- **Where**: decision 6 › "Bounds"; AC 21.
- **Issue**: killing the direct child does not close a pipe inherited by a grandchild (a Node CLI or wrapper script
  can spawn one). A reader that drains to EOF, or a join on the reader threads after the kill, then blocks past the
  10 s bound. AC 21 with the in-process `sleep_ms` emulator does not exercise this.
- **Fix**: start the probe in its own process group (`CommandExt::process_group(0)`, std) and kill the group on
  timeout, and/or stop waiting for the readers at the deadline (do not join them unbounded). If cheap, one test with
  an emulator rule or script that forks a sleeping child.

### D3: the sanitizer should also drop Unicode format characters

- **Where**: decision 7.
- **Issue**: `char::is_control` covers only `Cc`. Bidi overrides and isolates (`U+202A–U+202E`, `U+2066–U+2069`)
  and other `Cf` characters can reorder or hide text in the human's terminal and in the PR demo.
- **Fix**: drop `Cc` and `Cf` (at least the bidi set and zero-width characters); extend AC 22 with a `U+202E` case.
  The same applies to `Check.name` and `<dir>` passed through the sanitizer.

### D4: extend the verification item to "the probe writes nothing"

- **Where**: decision 6 › x-fogon-verify; "Security" › "No side effects".
- **Issue**: Fogón writes nothing, but the child may: Claude Code can create or update files under
  `CLAUDE_CONFIG_DIR` on any start (settings, `.claude.json`, migrations). If the human runs doctor as a different
  user with `--dir` pointing at the `fogon` user's dirs, that could leave files owned by the wrong user in the live
  runtime's config dirs.
- **Fix**: when confirming `claude auth status`, also confirm it leaves the config dir unchanged (list/mtime before
  and after). State in the README that `--host` must run as the agents' user (already planned) and print a hint when
  a role dir's owner differs from the current user (optional).

### D5: resolve `claude` only through absolute `PATH` entries

- **Where**: decision 6 › "Which binary".
- **Issue**: `Command::new("claude")` follows `PATH` as given; an empty or relative entry (`.`, `::`) resolves
  against the current directory, so running doctor inside a cloned repo could execute a planted `claude`.
- **Fix**: in the adapter's lookup (it already takes a `search_path` for tests), skip empty and relative entries and
  spawn the resolved absolute path. The emulator (FOGO-56) needs no change.

## Notes for the security review

- Check the probe uses an argument vector with constant args, `Stdio::null()` stdin, the 64 KiB caps and the kill
  path, and that no `Debug`/log of the `Command` or its environment is emitted.
- Check the read-only state open reuses `inspect.rs` (no create, no WAL side files written where avoidable).
- Check the demo output in the PR shows no real host name, token or personal path.
