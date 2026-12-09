# FOGO-156 security review (A4: connection to fogond, client, welcome)

- Pull request: #160, head `135f57581bc13cfdf39bf05969591840116ef99f`, base `develop`
- Threat model: `.fogon/reviews/FOGO-151-design.md` (N1, N3, N5; token, connection file, e2e-only paths)
- Result: **approved**, no blocking findings

## Scanners (CI, `security` workflow, run 48298108090, head 135f575, conclusion success)

| Scanner | Job | Result |
| --- | --- | --- |
| gitleaks | 148282776920 | pass, no leaks found |
| semgrep (`p/default`) | 148282776425 | pass, 518 rules on 1065 files, 0 findings |
| trivy (HIGH, CRITICAL) | 148282776892 | pass, clean |

Every other check on the head is green (crate, web-test, web-e2e, web-bundle, web-lint, web-licenses, deny, test,
coverage, lint, architecture, gate).

## Criteria table

The integration gate approved with all nine entries `NOT RUN` (no nextest id for web and desktop-crate tests). The table
covers every A4 criterion: AC15, AC16, AC16b, AC16c, AC17, AC18, AC19, AC20 and AC20b. ACD1 and ACD3 are folded into AC19
and AC20, and ACD2 into AC20b. The gate's id pattern does not accept `ACD*`; the human has explained this on the issue.
I checked each mapped test at the head and in the CI logs:

| Criterion | Test at head | Ran in CI | Exercises it |
| --- | --- | --- | --- |
| AC15 | `src-tauri/src/connection.rs` `connection::tests` (6 tests) | crate job, nextest 10/10 passed | yes: ok path, mode, owner seam, oversize, schema, url host/port/path, token, symlink, missing, dead pid, other owner, other exe, wrong name, late start; `Debug` of ok and of every refusal has no token |
| AC16 | `client.test.ts` "the client's requests" | web-test, 43 passed | yes: headers, UUID key, one 401 retry, second 401, errors carry code and status only |
| AC16b | `client.test.ts` "holding requests after a network failure" | web-test | yes: read and POST held, provider called again, nothing to the old URL, both sent to the new URL with the new token; refusal fails both with nothing sent |
| AC16c | `client.test.ts` path builder; `no-fogond-urls-outside-client.test.ts` | web-test | yes |
| AC17 | `apps/desktop/src/app/token-storage.test.ts`; `e2e/welcome.spec.ts` | web-test, web-e2e | yes |
| AC18 | `client.test.ts` health gate; `Welcome.test.tsx` | web-test | yes: 1.2.0 and 1.9.0 connect; 1.1.0, 2.0.0 incompatible with one request only; setup mode keeps routes on welcome |
| AC19 | `e2e/welcome.spec.ts` against a real `fogond` on a temp HOME | web-e2e, 13 passed | yes |
| AC20 | `apps/desktop/src/bundle.test.ts` (from A1, unchanged) | web-test | yes: a production build with no `__FOGON_E2E_CONNECTION__` |
| AC20b | manual, macOS, steps in the PR | n/a | for the human at The Pass |

The diff does not write to inherited or `/proc` descriptors and prints no forged runner lines.

## Review against the threat model

- **Connection file (Rust).** `symlink_metadata` refuses non-regular files and symlinks. On unix the file must be mode
  `& 0o077 == 0` and owned by the current uid; when the uid is unknown the file is refused (fail closed). The size is
  capped twice (metadata and a `take(4097)` read). Schema, `http://127.0.0.1:<1-65535>` (no leading zero, no path) and
  a token of 64 lowercase hex are checked before the process check.
- **Process check (N5).** The pid is looked up through `sysinfo`. The uid must equal this process's uid. The live
  `exe`, canonicalized, must equal the file's `exe`, canonicalized, and its name must be `fogond`. The process must have
  started no later than `started_at` + 1 s. Any mismatch answers `stale_connection_file` and gives the webview no URL
  and no token.
- **Token redaction (N5).** The `Token` newtype's `Debug` prints `[redacted]`, so the `Ok` variant is redacted.
  `Reason` carries no data. The token is serialized only to the webview, as required.
- **Webview token handling.** The token lives only in the `createClient` closure. It is not in `ClientState`, React
  context, query cache, URLs or errors. `FogondError` carries `code` and `status`; error codes from a response are
  limited to `^[a-z_]{1,40}$`.
- **N1.** After a network failure, `connectionLost()` clears the connection. `ready()` makes every later request wait
  for a single in-flight `connect()`, which calls the provider again. There is no path that sends to the old URL. A
  later failure invalidates again, which fails closed.
- **N3.** `buildPath` encodes each segment and refuses `""`, `.` and `..`. The validators match the spec patterns, and
  design rule 7 enforces the single builder.
- **Health gate.** A wrong major or a minor below 2 drops the connection. `ready()` then throws `incompatible` without
  sending.
- **E2E-only path.** The provider is a dynamic import behind `import.meta.env.MODE === "e2e"`, and AC20 checks the
  release bundle. In the Tauri shell, `__TAURI_INTERNALS__` always selects the command.
- **Untrusted text.** The welcome screen shows the daemon's `contract_version` only as a React text child.
- **Dependencies.** `serde_json` moves from dev to normal dependency (already in the tree). The `sysinfo` machete
  exception is removed. There are no new npm packages.

## Non-blocking findings

- **N1. TOCTOU between `symlink_metadata` and `File::open`.** In `connection.rs` `read_file`, the checks run on the
  path and then the path is reopened, following symlinks. A process of the same user could swap the file between the
  two calls. Impact is low: that process can already write `~/.fogon`, and the process check still applies. Hardening:
  open with `O_NOFOLLOW` and check `metadata()` of the open handle (mode, uid, size) instead of the path.
- **N2. Non-unix fails open on file privacy.** `is_private_to` returns `true` on non-unix targets, so a Windows build
  would skip the owner and mode checks. v1 is checked on macOS and Linux. Before any Windows build ships, add an ACL
  owner check or make the non-unix branch refuse.
- **N3. Items deferred to DevOps or later parts.** These are not security issues; I record them so they are not
  lost. The workspace dependency link (the Vite and tsconfig alias for now), the 80 % coverage threshold of
  `fogond-client`, and the Multica emulator in the E2E harness are all listed in the PR. The emulator arrives with the
  parts that show service data. The PR describes the screenshots of ACD2 but does not embed them; the human checks
  ACD2 at The Pass.
