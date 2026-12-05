# FOGO-15 design review (CISO): `fogon doctor` against Multica

Gate: `design_review`. Reviewed: `.fogon/specs/FOGO-15.md`, `.fogon/contracts/multica.yaml`,
`.fogon/adr/0001-rust-workspace-stack.md`, `.fogon/adr/0002-http-client-and-async-runtime.md` on branch
`fogon/FOGO-15` at `b4058ec`.

**Verdict: approved.** No blocking findings. Five non-blocking findings (N1–N5) for the Developer to apply and for
the `security_review` gate to check.

## Threat model

### Assets

| Asset | Sensitivity |
| --- | --- |
| `MULTICA_API_TOKEN` | High: full access to the Multica account (D32). Disclosure = account takeover. |
| `MULTICA_WORKSPACE` slug, `MULTICA_URL` | Low. The URL could carry a secret only through user info, which is rejected. |
| User's terminal and CI logs | Where output lands; a leak there is a leak of the token. |

### Inputs and trust boundaries

1. **Environment variables** (local user, trusted). Risks: malformed values (CR/LF in the token, URL with user
   info), echoing them in errors.
2. **Network between CLI and Multica** (untrusted). Risks: token in clear, token forwarded by redirect, TLS
   downgrade or verification bypass, proxy interception.
3. **HTTP responses from Multica** (untrusted, even from a legitimate server that is compromised). Risks: memory
   exhaustion through big bodies, slow responses, parser abuse, response data reaching the terminal or error
   messages.
4. **Supply chain**: new crates `reqwest`, `serde`, `tokio` and the rustls/`ring` tree.

### Abuse cases and how the spec handles them

| # | Threat | Handled by | Status |
| --- | --- | --- | --- |
| T1 | Token printed in stdout/stderr, errors or `Debug` | Security section; redacted `Debug`; AC10 on every path, tested in adapter and CLI | Covered |
| T2 | Token sent in clear over the network | `https` required, `http` only for exact loopback hosts; AC9 | Covered (see N1, N2) |
| T3 | Token forwarded to another host by a redirect | Redirects not followed; 3xx → `UnexpectedResponse`; AC7 tests 302 | Covered |
| T4 | Token sent where not needed | Only `/api/workspaces` gets `Authorization`; AC11 asserts `/api/config` gets none | Covered |
| T5 | Secret in the URL leaking through error messages | User info, query, fragment rejected; invalid URL never echoed (AC9); `reqwest` errors name the URL, which by then holds no secret | Covered |
| T6 | Memory exhaustion by a huge response body | 1 MiB cap → `UnexpectedResponse`; AC7 | Covered (see N3) |
| T7 | Hang on a slow or silent server | Connect 5 s, whole request 10 s; AC5, AC6 | Covered |
| T8 | Response body content echoed in errors | Bodies never copied into reasons; AC7 asserts body text absent | Covered |
| T9 | Untrusted `server_version` printed to the terminal (escape sequences) | Not addressed | N4 |
| T10 | Header injection / confusing errors from a token or slug with control characters | Not addressed | N5 |
| T11 | TLS verification disabled | Not stated as a rule | N2 |
| T12 | Vulnerable or badly licensed dependency | ADR 0002 limits the list; cargo-deny (advisories, licenses, sources) in `make check`; no `aws-lc-*` (AC14) | Covered |
| T13 | Enumeration, rate abuse, authorization gaps | N/A: local CLI, no server side, no persistence; the only authorization decision is Multica's | N/A |
| T14 | Data stored at rest | None: no persistence, no logging, no `.env` reading | N/A |

The spec's acceptance criteria include the security-relevant controls (AC7, AC9, AC10, AC11, AC14) and each one is
mapped to a test through a public interface against a simulated server. Nothing required is missing, so nothing
blocks.

## Findings

### N1 (non-blocking): environment proxies and the loopback `http` exception

- **Where:** spec, Behavior › Configuration (`MULTICA_URL`), and Non-goals ("proxies configuration beyond what the
  HTTP client does by default").
- **Issue:** `reqwest` honors `HTTP_PROXY` / `HTTPS_PROXY` / `ALL_PROXY` from the environment by default. With
  `https`, a proxy only sees a CONNECT tunnel, so the token stays encrypted. With the loopback `http` exception, a
  configured `HTTP_PROXY` that does not exclude localhost would receive the request, including
  `Authorization: Bearer <token>`, in clear, possibly on another machine. That breaks the spec's own claim that
  "the token is never sent in clear over a network".
- **Fix expected:** when the URL is loopback `http`, build the client with no proxy (`.no_proxy()`); or disable
  proxies altogether for this adapter. Add one unit/integration case (proxy env var set + loopback `http` → request
  goes direct). The `security_review` gate will check this.

### N2 (non-blocking): exact loopback match and no TLS bypass

- **Where:** spec, Configuration (`MULTICA_URL` rule) and Adapter.
- **Issue:** the loopback exception is only safe if the host comparison is on the parsed host and exact.
  `http://localhost.evil.example`, `http://127.0.0.1.nip.io` or `http://evil.example/localhost` must be rejected.
  Separately, nothing forbids `danger_accept_invalid_certs` / `danger_accept_invalid_hostnames` or an env switch
  to skip TLS verification.
- **Fix expected:** compare the parsed `host()` with `localhost`, `127.0.0.1` and `[::1]` exactly; add those three
  look-alike URLs to the AC9 validation table. No `danger_*` builder call and no option to disable certificate
  verification anywhere in the adapter.

### N3 (non-blocking): enforce the 1 MiB cap while reading

- **Where:** spec, Adapter step 3 (body larger than 1 MiB).
- **Issue:** `reqwest`'s `.json()` / `.bytes()` buffer the whole body with no limit, and `Content-Length` can be
  absent (chunked) or false. A check after buffering does not prevent the memory exhaustion it is meant to prevent.
- **Fix expected:** read the body incrementally (`Response::chunk()`), stop and return `UnexpectedResponse` as soon
  as the running total passes 1 MiB, then deserialize the buffered bytes. The AC7 oversize test should use a
  chunked response without `Content-Length` as well as one with it. (Deserializing bytes without a direct
  `serde_json` dependency is the Developer's problem under ADR 0002; if it needs `serde_json` directly, ask through
  the Chief of Staff as the ADR says, do not add it silently.)

### N4 (non-blocking): sanitize `server_version` before printing it

- **Where:** spec, Adapter step 2 and CLI output (`ok   orchestrator connection: version <server_version>`).
- **Issue:** `server_version` is untrusted network data and is the one response value printed to the terminal. A
  malicious or compromised server (or anything answering on the loopback port) can return ANSI/OSC escape sequences
  or newlines that rewrite the terminal, fake extra `ok` lines, or hide a `FAIL`. Impact is low (the attacker is
  the server that already receives the token) but the fix is trivial.
- **Fix expected:** accept the version only if it is short (e.g. ≤ 64 chars) and made of printable ASCII without
  control characters (a pattern such as `[0-9A-Za-z.+_-]+` is enough); otherwise report `unknown` (or
  `invalid`). Add one test with an escape sequence in `server_version`.

### N5 (non-blocking): token and slug that are not valid header values

- **Where:** spec, Configuration and Adapter constructor.
- **Issue:** a token or slug with a trailing `\r`, `\n` or other control character (common with `.env` files saved
  with CRLF) cannot be put in a header. Today that surfaces as a `reqwest` builder error mapped to some generic
  failure, with a confusing message and an unverified guarantee that the value is not echoed.
- **Fix expected:** validate both in the constructor (`HeaderValue::from_str` succeeds; build the `Authorization`
  value there and mark it sensitive), and return an error that names `MULTICA_API_TOKEN` / `MULTICA_WORKSPACE`
  without the value; CLI exits 1, no request sent. Trimming surrounding whitespace before validation is acceptable
  if documented. Cover it in the AC9/AC10 tests.

### Notes (no action)

- The contract says the adapter sends `X-Workspace-Slug` on every request, while the spec only lists it for
  `/api/workspaces`. The slug is not a secret; either is fine, but keep AC11 consistent with whichever is coded.
- Keep the token out of the client's default headers: default headers would send it to `/api/config` and fail AC11.
- Never format a `reqwest::Error` with `{:?}` into an `OrchestratorError`; use the short human reasons the spec
  lists.

## For `security_review`

Check N1–N5 in the diff, plus: AC14 with `cargo tree` (no `aws-lc-*`, no unapproved direct crate), redirect policy
set to none, timeouts set, token only on the `/api/workspaces` request, `Debug` redaction, and that dev-dependencies
(simulated server) pass cargo-deny.
