# FOGO-84 security review (CISO): E3b-3, the `fogon eval run` command

- Gate: `security_review`
- PR: #94 (`fogon/FOGO-84` → `develop`), head `8d88f6c`.
- Threat model: `.fogon/reviews/FOGO-84-design.md` (N1–N5 and "What to verify"), on top of `FOGO-82-design.md`,
  `FOGO-82-security.md` and `FOGO-83-security.md`.
- QA: `.fogon/reviews/FOGO-84-qa.md` (approved, imported by this review, with its evidence under
  `.fogon/reviews/FOGO-84-qa/`).
- Result: **rejected**. One blocking finding, three non-blocking. Rejection count for this gate: 1.

## Scanners (CI, `security` workflow run 47908974739, head `8d88f6c`)

| Scanner | Job | Outcome |
| --- | --- | --- |
| gitleaks | 146940976156 | pass |
| semgrep (`p/default`) | 146940975945 | pass |
| trivy | 146940975548 | pass |

Other required checks (run 47908974803): architecture, coverage, deny, lint and test all pass. No scanner reported
anything high or critical.

## Dependencies

- `Cargo.lock` gains one edge, `fogon-cli` → `uuid`, which is already locked.
- tokio's `signal` feature adds no package: `signal-hook-registry` was already on tokio's lock entry.
- No new package, as the design review required.

## Review against the threat model

| Item | Where | Verdict |
| --- | --- | --- |
| R2 refusal order | `eval_run.rs` `prepare` | OK. Markers and the agents' account come first, before any file read or engine call (QA saw the account refusal live). Then engine, image by tag, leftover listing, token from the keychain only, version, then `run_real` (plan, terminal). |
| R3 image id and version | `fogon-docker` `image_info`, `domain/container.rs` | OK. The id must be `sha256:` plus 64 hex digits, and goes through `ContainerImage::new`. A label that is missing (`<no value>`), empty, has spaces or is not numeric is `None`, which is refused. The compare is numeric with padding. The `LABEL` uses the same stage `ARG` as the checksummed binary. |
| R4 run roots | `eval_run.rs` `private_dirs`, `workspace.rs` `runs_under` | OK. `~/.fogon/eval-runs/<run id>` is created mode 700 and removed unless `--keep`; only each run root is mounted. |
| R5 terminal | `ConfirmTty` | OK. Stdin must be a terminal and `/dev/tty` must open; only `y`/`yes`. No `cfg`, environment or feature seam; tests use `script(1)`. The test keychain is compiled only with `debug_assertions` plus the feature (`store.rs`). |
| R6 run id | `run_id` | OK. Last 16 hex digits of `Uuid::now_v7()`, from nothing else. |
| R7 signals, N2, N3 | `watch_signals`, `real.rs` `Watchdog::watch` | OK. SIGINT, SIGTERM and SIGHUP set the flag. The watchdog checks it every ≤ 250 ms (`INTERRUPT_CHECK`), and the same `stopped_at` path runs the existing escalation: `docker kill`, SIGTERM, then SIGKILL to the client, plus a last kill by name. There is no second kill path. Before `y`, the signal thread removes the base directory and exits 2. `execute` checks the flag before each run. |
| R9 in-container install | `container_install.rs`, `eval_setup.rs` `container_turn` | OK. Exactly one regular non-symlink `<role>.json` (from `file_type`, not following links), bounded at 256 KiB, `deny_unknown_fields`. The role must match `CLAUDE_CONFIG_DIR`. Writes refuse a symlinked or wrong-kind path, through a temp file and rename. See N-A. |
| R9 login probe | `logged_in_with_token` | OK. 10 s timeout, output bounded and never printed, stderr discarded. Only `loggedIn` with `oauth_token` and exit 0 pass. |
| R9 the turn as a whole | `container_turn`, `fogon-evals/src/container.rs:283`, `preflight.rs:28` | **B-1.** |
| R10 mount roots (N-2, N1) | `preflight.rs` `wrong_mount` | OK. A `tmpfs` under `/proc` is allowed only at `PROC_MASKED` with root `/` or `/null`. Under `/dev`, a `tmpfs` is allowed only at `/dev` and `/dev/shm`. Tests cover root `/` at `/proc/x` and `/dev/x`. The `major:minor` refinement was optional and not done. |
| AC 67, N4 | `tests/eval_run.rs` | OK. The full argv is compared element by element. The client environment is checked against `CLIENT_ENV`'s nine names plus the token, and the README says why. |
| N5 `--keep` | `warn_keep`, README, `--help` | OK. |
| Secrets, error messages | whole diff | OK. The token is never in the argv, `--help` or output. Container names from `ps` are printed through `printable` and never passed back. |

## Blocking findings

### B-1: every real turn is refused by the preflight, because the host sets `MULTICA_CLI_PATH`

- **Where:**
  - `crates/fogon-evals/src/container.rs:283` sets `("MULTICA_CLI_PATH", STAND_IN)` in the container's `-e` list.
    The AC 67 test asserts it is there.
  - `crates/fogon-core/src/evals/domain/preflight.rs:28`: `FORBIDDEN_PREFIXES = ["MULTICA_", "ANTHROPIC_"]`.
  - `container_turn` runs `preflight(&ContainerHost)` over the process environment before the install (R9.1).
- **Issue:**
  - Inside the container the preflight sees `MULTICA_CLI_PATH` and returns `Finding::Variable`. `container_turn`
    exits 3, the turn is `refused`, and `run_real` stops the invocation.
  - This happens on every run, so R9 / AC 84.6 ("`container-turn` runs the turn") cannot hold, and the human's
    confirmation run is certain to fail.
  - No test reaches it. The binary tests use a scripted `docker`, the turn tests call `install_role` directly, and
    `eval setup`'s smoke check runs `--preflight-only` without the run's environment.
  - It fails closed (no tokens are spent). But the fix changes a security control, the E7 prefix rule (N24), so it
    must come through this gate and not after `ready_for_human`. A broad fix, such as dropping `MULTICA_` from the
    prefixes or skipping the variable check for the turn, would reopen what N24 closed: `MULTICA_TOKEN` or
    `MULTICA_SERVER_URL` leaking into the container.
- **Fix:**
  - Allow exactly one name of the prefix, `MULTICA_CLI_PATH`, and only when its value is the image's stand-in path
    (the `STAND_IN` constant, `/opt/fogon/stand-ins/multica`). The preflight will need that one value; the finding
    still names the variable, never its value. Every other `MULTICA_*` stays a finding, and so does
    `MULTICA_CLI_PATH` with any other value.
  - Unit tests: the stand-in value passes; another value and `MULTICA_TOKEN` are findings.
  - A test that keeps the two lists from drifting: run `preflight` over a fake view whose environment is exactly the
    `env` of the `ContainerSpec` that `ContainerWorkspace` builds for a run, and expect no finding. Either list can
    then change only if the other changes too.

## Non-blocking findings

### N-A: the in-container install does not repeat the installer's "guard not owned by the installing user" check

- **Where:** `container_install.rs` `install_from_source`, compared with E16 ("with the existing installer ... the
  guard is owned by root, so the installer's rule ... holds").
- **Issue:** the install writes through its own `write_inside`, not the host installer, so that ownership check never
  runs. Inside the container the guard lives on a read-only root file system and is owned by root (E11), and the
  preflight refuses a writable root. So the check would always pass and the risk is nil today.
- **Fix:** none required. If the image layout changes, add a `symlink_metadata(GUARD)` uid-0 check.

### N-B: the README overstates what bounds an orphaned container

- **Where:** `evals/README.md`: "the container keeps running until its own `--max-turns` or timeout".
- **Issue:** the timeout is enforced only by the host watchdog. A container orphaned by a SIGKILL or a crash of
  `fogon` has no timeout of its own, so only `--max-turns` bounds it.
- **Fix:** drop "or timeout".

### N-C: the login probe's reader is joined without a deadline

- **Where:** `eval_setup.rs` `logged_in_with_token`, `reader.join()`.
- **Issue:** if `claude auth status` leaves a grandchild holding stdout, the read can outlive the 10 s kill. The host
  watchdog still bounds the turn, so this is only a slower refusal.
- **Fix:** optional. Drop the reader after the deadline instead of joining it.

## QA's files

- One report, `FOGO-84-qa.md` (5286 bytes), and one evidence file, `pass-11-eval-run.evidence.md` (14613 bytes).
  Both are UTF-8 text, under 2 MiB, and their names match the required patterns.
- Imported as `.fogon/reviews/FOGO-84-qa.md` and `.fogon/reviews/FOGO-84-qa/pass-11-eval-run.evidence.md`.
- QA's pass is consistent with the code, but no test it cites runs `container_turn` with a run's environment, which is
  how B-1 got through.

## What to verify on the next pass

- B-1's exemption is one exact name with one exact value, and the "spec environment through the preflight" test
  exists.
- Nothing else in the diff changes.

## For the human (`ready_for_human`), not run by any agent

- The confirmation run in the PR body: the command, the prompt (`Spend up to 4000000 tokens (~$160.00 ...; cap
  5000000) on 2 runs? [y/N]`), and the 5,000,000 cap that no flag raises.
- The opt-in Docker tests (`FOGON_TEST_DOCKER=1`) on Colima, as for FOGO-82.

---

# Second pass (head `720118e`, fix in `d7fd39d`)

**Result: approved.** Zero blocking findings. Rejection count for this gate stays at 1.

## Scanners (CI, `security` workflow run 47930810383, head `720118e`)

| Scanner | Job | Outcome |
| --- | --- | --- |
| gitleaks | 147018398803 | pass |
| semgrep (`p/default`) | 147018398617 | pass |
| trivy | 147018398186 | pass |

No high or critical result. On code head `d7fd39d`, all 8 checks passed (runs 47930193343 and 47930193298).

On `720118e`, `test` (run 47930810636, job 147018400513) **failed**. `720118e` differs from `d7fd39d` only in
`.fogon/reviews/FOGO-84-integration.md`, so the same code passed `test` one commit earlier: this is a flaky test,
not a change. I could not read the job log: `gh run view --log-failed` cannot write its cache in my sandbox, and the
guard blocks the raw API. If the flaky test is one of this PR's pty or signal tests (AC 78), the Developer should find
the race before merge; a flaky kill test can hide a real race in the stop path. This is an open item for the merge
gate, not a security finding.

## Findings of the first pass

| Finding | How `d7fd39d` handles it | Status |
| --- | --- | --- |
| B-1 | `preflight` skips the variable finding only when the name is `STAND_IN_VARIABLE` (`MULTICA_CLI_PATH`) **and** `env_value(name)` is exactly `STAND_IN_PATH` (`/opt/fogon/stand-ins/multica`). The value is compared and never reported. Both constants live in `fogon-core`, and `ContainerWorkspace::container_spec` uses them, so the two lists share one source. Tests: the stand-in value passes; `""`, `/usr/bin/multica` and `/opt/fogon/stand-ins/multica/x` are findings; `MULTICA_TOKEN`, `MULTICA_SERVER_URL` and `MULTICA_CLI_PATH2` with the stand-in value are findings. `the_environment_of_a_run_passes_the_preflights_variable_rules` runs `preflight` over the `env` of the real `container_spec` plus the token name and expects no variable finding. | Resolved |
| N-A | No change, as allowed. | Accepted |
| N-B | README now says only `--max-turns` bounds an orphaned container. | Resolved |
| N-C | Not done (optional). | Accepted |

Nothing else in the code changed. The diff since `e2697fe` touches only `preflight.rs`, its tests, `domain/mod.rs`
(exports), `eval_setup.rs` (`env_value` of the container host), `fogon-evals` `container.rs` and its tests, the README
and the integration report.

## QA's files

One report, `FOGO-84-qa.md` (3202 bytes), and one evidence file, `pass-12-eval-run.evidence.md` (12430 bytes). Both are
UTF-8 text, and their names match the required patterns. The report is imported over the first-pass report; the
evidence goes to `.fogon/reviews/FOGO-84-qa/pass-12-eval-run.evidence.md`, next to pass 11.

## For the human (`ready_for_human`), not run by any agent

- The confirmation run in the PR body: `fogon eval setup`, then the `eval run` command with `--case
  ciso-rejects-missing-auth`. The expected prompt is `Spend up to 4000000 tokens (~$160.00 at API prices; cap 5000000)
  on 2 runs? [y/N]`. The cap is 5,000,000 tokens and no flag raises it. B-1 shows that only this run proves the
  container turn end to end; if a container is refused, the issue goes back to `in_dev`.
- The opt-in Docker tests (`FOGON_TEST_DOCKER=1`) on Colima.
- Before merging: rerun the failed `test` job on `720118e`, and if it fails again, name the test.

## Reflection

What I caught: B-1, a conflict between two lists that each part built correctly on its own (the preflight's prefix in
E3b-1, the run environment in E3b-2). No fake-based test could see it. Next time, at the part that first joins a
security check with the real input it checks, ask for a test that feeds the real producer's output into the check.

---

# Third pass (head `8b4cb61`, fix in `7ffbe53`, after the human's confirmation run)

**Result: approved.** Zero blocking findings, one non-blocking note. Rejection count for this gate stays at 1.

The human's confirmation run failed: both turns exited 1 in about 1 s, with 0 tokens and no reason shown. `7ffbe53`
makes a failed turn say why, and stops a run that never reached the model from printing a comparison. It is the only
code change since my approval on `720118e`. `8b4cb61` adds only the integration report.

## Scanners and checks (head `8b4cb61`)

| Scanner | Job | Outcome |
| --- | --- | --- |
| gitleaks | 147091958238 | pass |
| semgrep (`p/default`) | 147091957954 | pass |
| trivy | 147091958253 | pass |

Security workflow run 47951925237. Run 47951925267 (architecture, coverage, deny, lint and test) also passes, so all
8 checks are green on this head. No high or critical result.

## Review of `7ffbe53`

The new surface is text the agent can write, because the container's stream reaches the host's terminal and the
record. The agent can write to Claude Code's stdout through `/proc/<pid>/fd/1`, so a `result` line can be forged.

| Item | Where | Verdict |
| --- | --- | --- |
| Token in `reason` | `real.rs` `reason_of` | OK. The token is replaced first, then the text is cut to 200 characters, then passed through `printable`. That order fixes the earlier cut-then-redact order. `redact()` also scrubs `Turn::reason` before the record is written. Tests cover a token in a `result` line and a token across the 200-character cut. |
| Terminal injection | `real.rs` (finding line), `eval_run.rs` | OK. The finding goes through `printable` before it is printed. |
| Memory and CPU | `real.rs` `on_line` | OK. `last_line` now keeps the whole line instead of 200 characters, but the adapter's `read_bounded_line` caps a line at `MAX_LINE_BYTES` + 1 (1 MiB). `result_text` parses JSON only for lines that start with `{` and contain `"result"`, and keeps only the last one. |
| A forged `result` line | `provider.rs` `result_text_of` | OK. It changes only the shown reason. It cannot change the outcome, the usage count, the cap or `failed_before_model`, which comes from the recorded usage and exit code, not from this text. |
| "No comparison" summary | `eval_run.rs` `summarize` | OK. Exit code 1, as for any incomplete run. A partial case prints a warning before the comparison. |
| Record format | `record.rs` `Turn::reason` | Optional field, `skip_serializing_if` and `default`, so older records still load. Reuse compares `inputs`, not turns. The human asked for the reason in the record. |

### N-D (non-blocking): the fallback reason is redacted only by exact match

- **Where:** `reason_of` when there is no `result` line (`last_line`, raw).
- **Issue:** the `result` path is JSON-decoded, so a token inside it matches and is redacted. The raw fallback line is
  not decoded, so an agent that prints the token with JSON `\u` escapes, or split, would not be matched. This is the
  same limit `redact()` has on every field. The agent already holds the token, and the record stays on the human's
  machine.
- **Fix:** none required now. If records are ever shared outside the human's machine, redact the token's encoded
  forms too.

## QA's files

One report, `FOGO-84-qa.md` (3351 bytes), and one evidence file, `pass-13-eval-run.evidence.md` (12428 bytes). Both are
UTF-8 text, and their names match the required patterns. The report replaces the second-pass report; the evidence is
imported next to passes 11 and 12.

## For the human (`ready_for_human`)

- Re-run the same confirmation run. If it fails again, its line should now say why, for example `authentication_failed`.
  A rejected token is fixed with `fogon eval setup --rebuild`, which asks whether to replace the token.
- Last time, the `test` failure on `720118e` did not repeat on later heads.

---

# Fourth pass (head `0f89265`, D75 in `a1f927a` and `73d9a7b`)

**Result: approved.** Zero blocking findings, one non-blocking note. Rejection count for this gate stays at 1.

The human's second confirmation run showed `Refusing to start without a working sandbox`. The human decided D75: inside
the eval container, Claude Code's OS sandbox is off and the container is the boundary. Do not install bubblewrap, and
do not loosen the container. The decision is the human's; this pass checks that the code does only that.

## Scanners and checks (head `0f89265`)

| Scanner | Job | Outcome |
| --- | --- | --- |
| gitleaks | 147114064386 | pass |
| semgrep (`p/default`) | 147114063579 | pass |
| trivy | 147114063370 | pass |

Security workflow run 47958378978: no high or critical result. In run 47958379611, architecture, coverage, deny and
lint pass, and `test` was still running when I wrote this. All 8 checks passed on code head `8c75c5a` (runs 47957832860
and 47957832780); `0f89265` adds only a review document.

## Review of D75

| Item | Where | Verdict |
| --- | --- | --- |
| Only the eval path changes | `install/mod.rs` `layout` vs `layout_with`, `rendered_files` | OK. `layout` (used by `fogon permissions install` and its check, lines 350 and 457) passes `os_sandbox: true`. Only `rendered_files`, which is `pub(crate)`, passes `false`. Its two callers are both eval-only: `container_install.rs` (the in-container install) and `provider.rs` `ClaudeInstallRenderer::expected` (the host-side tamper check). So the install and the tamper check stay byte-equal. |
| Only the two flags change | `render.rs` `sandbox` | OK. `enabled` and `failIfUnavailable` follow `os_sandbox`; `allowUnsandboxedCommands: false`, the file-system and network fields, the guard hook, the deny rules and the attribution are unchanged. `the_eval_container_render_differs_from_production_only_in_the_os_sandbox` checks this for all six roles. `every_role_runs_bash_in_the_os_sandbox` pins production. |
| The container is not loosened | `fogon-docker` `run_args`, Dockerfile | OK. The argv allow-list (AC 67) and the Dockerfile are unchanged by D75: no bubblewrap, no seccomp or namespace flag. |
| Dependencies | `Cargo.lock` | Unchanged since the first pass: only the `fogon-cli` → `uuid` edge. |
| Opt-in Docker test | `tests/eval_setup.rs` `claude_code_gets_past_the_sandbox_check_with_the_eval_settings` | Test-only. It runs with no token and makes no API call; it is not run in CI. |
| D75 in `DESIGN.md` | `73d9a7b` | Matches the human's decision, including the rejected option B. |

### N-E (non-blocking): the sandbox's network and file-system lists are inert in the container, and the docs do not say so

- **Where:** D75 in `docs/DESIGN.md` ("Los demás ajustes del rol siguen como se generan: el guard, los permisos y la
  lista de red"), and `evals/README.md`, which does not mention D75.
- **Issue:** with `sandbox.enabled: false`, Claude Code no longer enforces the `sandbox.network` allowed domains or the
  `sandbox.filesystem` rules. They stay in the file but do nothing. In the container the agent's processes have the
  container's egress (the default bridge, every host, per ADR 0014 option A), not the role's domain list. The guard hook
  and the permission rules still apply. Reading D75 as "the network list still applies" would overstate the control.
  This changes nothing ADR 0014 had not already accepted: the network list was never the eval's egress control.
- **Fix:** one sentence in `evals/README.md`, the section on what the container can and cannot see: the OS sandbox is
  off (D75); the role's sandbox network and file-system lists are not enforced inside the container; egress is the
  container network (ADR 0014); the guard and the permission rules still apply. Optionally, make the D75 wording say
  "the list stays in the file". This is for the human or a follow-up and does not block.

## QA's files

One report, `FOGO-84-qa.md` (3443 bytes), and one evidence file, `pass-14-eval-run.evidence.md` (12428 bytes). Both are
UTF-8 text, and their names match the required patterns. The report replaces the third-pass report; the evidence is
imported next to passes 11 to 13.

## For the human (`ready_for_human`)

- Before the third confirmation run, run the opt-in Docker test once:
  `FOGON_TEST_DOCKER=1 FOGON_TEST_IMAGE=fogon-eval:<tag> cargo test -p fogon-cli --test eval_setup claude_code_gets`.
  It shows, with no token and no API call, that Claude Code gets past the sandbox check.
- Then the same `confirm.sh`. A new image tag is expected only if the Dockerfile, `Cargo.lock` or `crates/` changed;
  they did, so run `fogon eval setup` first.

---

# Fifth pass (head `cf4ac6a`, code in `b6476f4`, merged as `3a9cc7d`)

**Result: approved.** Zero blocking findings, no new notes. N-E from the fourth pass is still open and does not block.
Rejection count for this gate stays at 1.

The human's third confirmation run ran the model end to end, and the CISO under test judged correctly. The case failed
on two harness gaps: the clone's `origin` named a host path the container cannot see, and the stand-in did not support
`issue metadata get` or `list`. `b6476f4` fixes both. `cf4ac6a` adds only a review document.

## Scanners and checks (head `cf4ac6a`)

| Scanner | Job | Outcome |
| --- | --- | --- |
| gitleaks | 147145129109 | pass |
| semgrep (`p/default`) | 147145128846 | pass |
| trivy | 147145129111 | pass |

Security workflow run 47967573985: no high or critical result. In run 47967573982, lint, architecture and deny pass.
`test` and `coverage` were still pending when I wrote this. All 8 checks passed on code head `3a9cc7d` (runs 47966999228
and 47966999227, per DevOps and QA). `cf4ac6a` changes only review documents.

## Review of `b6476f4`

| Item | Where | Verdict |
| --- | --- | --- |
| Remote rewrite | `fogon-evals/src/workspace.rs` `clone_into_run` | OK. The new URL is `<mount>/origin.git`, and the mount is the constant `EVAL_MOUNT` (`container.rs:162`, the only caller of `mounted_at`), so nothing the agent controls feeds it. It runs on the host before any turn, on a clone made with `--template=` (no hooks), through the existing `git` helper (`env_clear`, run env only, stdin null, stderr shown through `printable` and cut to 200 chars). The remote stays a local path inside the run root, so the agent still cannot push anywhere outside the fixture. Host-side runs (no mount) are unchanged. |
| Test | `tests/container.rs` | Asserts `url = /eval/origin.git` and that no host path appears in the clone's `.git/config`. This also pins that host paths do not leak into the container. |
| Stand-in `metadata get` / `list` | `fogon-agent-cli-emulator/src/multica.rs` | OK. Both are read-only on the in-memory state of the run: no file read, no new path handling. They use the existing `parse` and `issue_index` helpers, so an unknown flag, a missing `--key` or an unknown issue fails like the other calls. Values are the agent's own earlier `set`, printed back to the agent, and do not reach the host terminal. |
| Fidelity | same | The output format is the Developer's choice. If real `multica` prints something else, a case can pass against the stand-in and behave differently in production. This is a correctness concern for the eval, not a security one, and the human can check it in the fourth run. |
| Dependencies | `Cargo.lock`, `Cargo.toml` | Unchanged. |

## QA's files

One report, `FOGO-84-qa.md` (3294 bytes), and one evidence file, `pass-15-eval-run.evidence.md` (12428 bytes). Both are
UTF-8 text, and their names match the required patterns. The report replaces the fourth-pass report. The evidence is
imported next to passes 11 to 14, and each import is byte-identical to the download.

## For the human (`ready_for_human`)

- Run `fogon eval setup` (`crates/` changed, so the image tag changes), then the fourth `confirm.sh`. Check that
  `effects.branches` contains `fogon/EVAL-4` and that `unsupported_calls` is 0.
- Compare the stand-in's `metadata get` output (the bare value, or nothing for a missing key) with what real `multica`
  prints.
