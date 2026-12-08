# FOGO-95 security review (CISO)

Gate: `security_review`. Pull request #116, head `e6556dcf1662b7d48b79a9c69937dc9ca49b6844`.
Result: **approved** (0 blocking, 3 non-blocking).

Inputs: the QA report (`FOGO-95-qa.md`, approved, `PASS (CI)` for AC39–AC40e with named tests, no live run), the
diff, and the threat model in `.fogon/reviews/FOGO-95-design.md` (pass 1 and pass 2).

## Scanners (CI, `security` workflow run 48094438949, on the head commit)

| Scanner | Job | Outcome |
| --- | --- | --- |
| gitleaks | 147576609177 | pass |
| semgrep (`p/default`) | 147576608514 | pass |
| trivy | 147576608974 | pass |

The earlier red gitleaks run (job 147311981880) had a single finding, FOGO-96's fixture (`untrusted.rs:164`,
`c65a9f1`), which #110 now ignores. Nothing came from C8. The other required checks also pass on the head (run
48094438680: lint, test, coverage, architecture, deny).

## Design findings, checked in the code

| Finding | Where it is done | Status |
| --- | --- | --- |
| F1 `strip_remote_url` | `repo_url.rs` `scheme_len` (leading `^[A-Za-z][A-Za-z0-9+.-]*://` only), `userinfo_span` (last `@` of the whole URL), `strip_remote_url` removes the span before cutting `?`/`#` | done |
| F1 tests | `strips_credentials_from_remote_urls` has the three leaking URLs; `a_credential_never_survives_whatever_its_shape` covers 4 schemes × `@ / ? # ://` inside the userinfo × 6 tails (`@` and `://` in the query/fragment) × 3 hosts × 3 paths, asserting neither half of the credential appears, for both functions (≥ 1,000 cases) | done |
| N1 `redact_userinfo` | Rebuilt on `userinfo_span`; the one changed old case is stated | done |
| N2 `.git/config` | `setup.rs` `read_checked`: `File::open`, `fstat` with `(dev, ino)` compared to the `symlink_metadata`, regular, `len ≤ 64 KiB`, `take(MAX_CONFIG + 1)` with a size check after the read | done |
| N3 blocking thread | `inspect`: `spawn_blocking` inside `tokio::time::timeout(INSPECT_DEADLINE)` → `500 internal`; `checked_path` refuses everything when `home` is `None` (`main.rs`: `canonicalize(&home).ok()`) | done |
| N4 `gh` kill | `gh_status.rs` `exits_zero_within`: `Instant` deadline with `try_wait` polling, `process_group(0)`, `/bin/kill -KILL -<pgid>`, `Child::kill` fallback, then `child.wait()` on every path. Test `a_slow_gh_is_killed_with_its_whole_group` checks the grandchild and the zombie | done |
| N5 doctor text | `report_body`/`escaped`: control and `is_cf` characters escaped in `name`, `detail` and notes, then cut to 200 / 500 | done |
| N6 format characters | `strip_remote_url` returns `None` for `is_control`, `is_whitespace`, `is_cf` | done |
| FOGO-85 N1 | AC40c: `ac40_ac40c_...` checks the stripped URL, and that the secret appears in no reply and no daemon output | done |

## Review by hand

- **Path rules:** `checked_path` checks length, NUL, `canonicalize == raw`, strictly under the canonical home
  (`Path::starts_with` is component-wise, and home itself is refused), and a directory by `symlink_metadata`. Errors
  are `&'static str` and never carry the path or an `io::Error`.
- **Reads:** only `symlink_metadata` on `.git`, `.fogon` and its four entries, and one bounded read of
  `.git/config`. No directory listing, no `git` process.
- **Parser:** `origin_url` slices only at char boundaries (`split_once`, `find` on chars). An unknown escape or a
  trailing `\` gives `None`. There is no panic path on untrusted input.
- **`gh`:** found only through absolute `PATH` entries, environment cleared to `PATH`, `HOME`,
  `GH_PROMPT_DISABLED` and `NO_COLOR`, all three stdio streams `/dev/null`, exit code only.
- **Keychain:** the value is read and dropped inside `spawn_blocking`. Only `is_some()` leaves, and a keychain
  error is `500` with a fixed message.
- **Locks:** `serialized` holds a `tokio::sync::Mutex` per route for doctor and the setup check; each run is bounded
  (the orchestrator client timeouts, the `gh` deadline).
- **Routes:** all four sit behind the C1 middleware in the same router (Host, Origin, bearer, JSON content type
  for `POST`). The inspect body must be an object with exactly one member, the string `path`.
- **Dependencies:** none new outside the workspace (only the `fogon-host-runtime` path dependency in
  `fogon-daemon`; `Cargo.lock` +1).
- **Fixtures:** credentials are built at run time (`concat!`, `format!`), so gitleaks passes.

## Non-blocking findings

- **S1. A credential that itself looks like a scheme is not stripped.** The generated check skips the case
  `<a>://<b>@host:o/r` with no scheme and the credential alone. `scheme_len` takes `<a>://` for a scheme, so `<a>`
  is returned. This needs a user name of letters followed by `://`. No git URL or token has that shape, so I accept
  it, but the skip comment should say it is a known gap, not "nothing to strip".
- **S2. An unquoted `#` in a password is cut before stripping.** `url = https://u:pa#ss@host/o/r` (unquoted) is read
  as `https://u:pa`, the same as git reads it, and returned as is. The value git itself uses has no userinfo, so
  `pa` sits where the host is. It is a broken remote that never worked. Accepted; a later hardening could refuse a
  scheme URL whose authority holds a `:` followed by no digits.
- **S3. A `gh` that exits before the deadline leaves its group alone.** If `gh` exits 0 or 1 in time but leaves a
  helper in its group, the group is not killed. `gh auth status` does not do this. Accepted for v1.

The residual accepted at design time stands: a FIFO swapped in between the metadata check and `open` blocks one
blocking thread, and the request still answers at 5 s.
