# FOGO-57 design review (CISO): FOGO-54 Part C, spec revision 2

Spec: `.fogon/specs/FOGO-54.md` revision 2 at `50f0b97` on `fogon/FOGO-57` (only Part C and one emulator addition
changed). Contract `.fogon/contracts/multica.yaml` 1.2.1, unchanged. No ADR, no new production dependency.
Previous review: `.fogon/reviews/FOGO-54-design.md` (revision 1, approved with D1–D5 non-blocking).

**Verdict: approved (0 blocking, 6 non-blocking).** Revision 2 reduces exposure compared with revision 1 (account
data never deserialized, cleared-environment probe, absolute binary). Findings D1–D5 of the FOGO-54 review are not
addressed by revision 2 and still apply to this sub-issue; they are restated below (D1–D5) so the Developer has them
here, plus one new finding (N1). `security_review` checks how each was handled.

## Threat model (delta for revision 2)

- **What changes**: per role, two `claude auth status` probes instead of one: probe 1 in the inherited environment
  plus `CLAUDE_CONFIG_DIR` (pass/fail), probe 2 only when probe 1 is logged in, with `env_clear()` and only `HOME`,
  `PATH`, `CLAUDE_CONFIG_DIR` (informational). stdout parsed as JSON into `loggedIn` + `authMethod` only. A new
  "shared credential" line. The emulator can find its script next to `argv[0]`.
- **Assets**: agents' Claude credential (`CLAUDE_CODE_OAUTH_TOKEN`, shared by every role on the Mac mini, verified
  2026-12-06); account data printed by `claude auth status` (e-mail, organization); Fogón's Multica token in doctor's
  environment; the human's terminal and the public PR demo; the live runtime's role config dirs.
- **Inputs and trust**: `auth status` stdout/stderr/exit code (untrusted); `--version` output (untrusted, decision 7);
  `--host`/`--dir` (local user); emulator script (dev-only).
- **Trust boundaries**: Fogón → child processes on the host (two environments now); child output → terminal.
- **Abuse cases**:
  - Account data / token disclosure through output: only two fields deserialized, `authMethod` validated against
    `[a-z0-9_.-]{1,40}` else `unknown`, raw stdout/stderr never printed, failure reasons are fixed strings with only
    exit code / io error kind; AC 21–22 with a fake e-mail in stdout and stderr and a token canary. Handled.
  - Misreading the answer (false "logged in"): exit code cross-checked with `loggedIn`, inconsistent or non-JSON →
    `probe failed`, never "logged in"; AC 21. Handled. Revoked-but-local token remains a documented residual.
  - Credential widening in probe 2: environment cleared, only three variables passed; the token cannot reach probe 2
    (AC 20 marker test). Handled; it gives the child less, never more.
  - Binary substitution between probes: resolved once, same absolute path for all spawns. Handled (see D5 for
    relative `PATH` entries).
  - Resource exhaustion: 10 s timeout, 64 KiB caps with drain, null stdin, sequential (≤ 11 children); large JSON
    cut → invalid → `unrecognized output`; serde_json recursion limit bounds nesting. Handled for the direct child
    (see D2).
  - Single point of failure of the shared token: now made visible by the shared-credential line, no secret read or
    compared to detect it (holds by construction). Accepted as the intended D32 setup.
  - Injection: argument vector, constant args, role ids from the fixed pack, no shell. Handled.
  - Emulator lookup next to `argv[0]`: dev-only binary, never shipped (AC 16); see N1.
- **Acceptance criteria**: AC 20 (only allowed invocations, cleared env proven by marker, no probe 2 when logged
  out), 21 (answer table), 22 (no token, no account data, including stderr), 24 (symlinks not followed, no probe),
  25 (timeouts), 26 (sanitizing, 1 MiB), 27 (usage error before any spawn), 28 (no codex spawn), 29 (dependency
  boundary) cover the security-relevant behavior.

## Blocking findings

None.

## Non-blocking findings

### D1 (carried over): do not pass Fogón's Multica token to probe 1

- **Where**: decision 6 › "Environment" (probe 1 inherits the process environment); "Security" › "Secrets".
- **Issue**: doctor's environment holds the variable named by `orchestrator.token` (for example
  `MULTICA_API_TOKEN`), possibly broader than any agent's. Probe 1 passes it to whatever `claude` is resolved; `auth
  status` does not need it.
- **Fix**: remove the variable named by `orchestrator.token` (or all `MULTICA_*`/`FOGON_*`) from probe 1's
  environment; keep the rest so it still sees what an agent sees. One test: canary in that variable, emulator rule or
  log shows it unset.

### D2 (carried over): bound the timeout even with descendants holding the pipes

- **Where**: decision 6 › "Bounds"; AC 25.
- **Issue**: killing the direct child does not close pipes inherited by a grandchild (Node CLI, wrapper script);
  draining to EOF or joining reader threads can block past 10 s. Now up to 11 probes per run.
- **Fix**: `CommandExt::process_group(0)` and kill the group on timeout, and/or never join readers past the
  deadline. A test with a rule that forks a sleeping child if cheap.

### D3 (carried over): sanitizer drops Unicode format characters too

- **Where**: decision 7.
- **Issue**: `is_control` covers only `Cc`; bidi overrides/isolates (`U+202A–U+202E`, `U+2066–U+2069`) and
  zero-width characters can reorder or hide text in the terminal and the PR demo (version line, `Check.name`,
  `<dir>`). `authMethod` is already safe by its pattern.
- **Fix**: drop `Cc` and `Cf` (at least bidi and zero-width); add a `U+202E` case to AC 26.

### D4 (carried over): the probe writes nothing to the live config dirs

- **Where**: "Security" › "No side effects".
- **Issue**: Claude Code may create or update files under `CLAUDE_CONFIG_DIR` on start; probe 2 now runs it a second
  time per role. Run as another user with `--dir` at the `fogon` user's dirs, that could leave files owned by the
  wrong user. The 2026-12-06 check did not confirm the dir stays unchanged.
- **Fix**: README states `--host` must run as the agents' user (planned); optionally print a hint when a role dir's
  owner differs from the current user. The human's post-merge manual run can compare a listing before/after.

### D5 (carried over): resolve `claude` only through absolute `PATH` entries

- **Where**: decision 6 › "Which binary for the probes".
- **Issue**: the new once-only resolution is good, but the spec does not say empty or relative entries (`.`, `::`)
  are skipped; resolving them makes a planted `./claude` in the current directory (a cloned repo) the probed binary.
- **Fix**: in the search-path lookup skip empty and relative entries; add a unit test with `PATH=".:<emulator dir>"`
  and a `claude` in the cwd.

### N1 (new): emulator script lookup only for an absolute `argv[0]`

- **Where**: decision 8 addition.
- **Issue**: if `argv[0]` has no directory (invoked through `PATH` by a shell, which passes the bare name), "the
  directory of the path it was invoked by" is the current directory, so the emulator would read a
  `fogon-provider-emulator.json` from wherever it is run (whose `log` can append to any absolute path). Dev-only and
  low impact.
- **Fix**: use the next-to-`argv[0]` lookup only when `argv[0]` is absolute; otherwise keep the "is not set" error.

## Notes for the security review

- Probe 2: `env_clear()` then exactly `HOME`, `PATH`, `CLAUDE_CONFIG_DIR`; no `Debug` of the `Command` or of the
  parsed struct beyond the two fields; the deserialize struct has no catch-all (`flatten`) field.
- Failure reason strings never include stdout/stderr bytes (only exit code, signal, io error kind).
- Demo output: only the fake token (`fake-token-for-demo`) and fake e-mail, grep check present, no real host name or
  personal path.
- Status of D1–D5 and N1 in the PR description.
