# FOGO-95 design review (CISO)

## Pass 2 (spec revision 2, `25ed3b2`): approved

| Finding | Resolution in the spec | Status |
| --- | --- | --- |
| F1: credential leak in `strip_remote_url` | Scheme form only by a leading `^[A-Za-z][A-Za-z0-9+.-]*://`; userinfo removed up to the last `@` of the whole URL before the query and fragment are cut; scp-like user kept only when exactly `git`. AC40d has the three leaking URLs plus `https://u:to/k@host/o/r`, and a generated check of ≥ 1,000 combinations with `@`, `/`, `?`, `#`, `://` inside the userinfo and `@`, `://` in the query/fragment, asserting neither half of the credential appears | fixed |
| N1: `redact_userinfo` | Rebuilt on one shared private helper; AC40d cases | fixed |
| N2: `.git/config` read | `symlink_metadata`, `open`, `fstat` with same device and inode, regular, ≤ 64 KiB; read bounded with `take(64 KiB + 1)`; unit cases in AC40b | fixed, with an accepted residual (below) |
| N3: blocking thread, `$HOME` | `spawn_blocking`, 5 s deadline (`500 internal`), fail-closed `400 invalid_path` without a canonical `$HOME`; AC40a unit case | fixed |
| N4: `gh` kill | Own process group, `Instant` deadline with `try_wait`, `/bin/kill -KILL -<pgid>`, `Child::kill` fallback, then wait; AC39a grandchild case (`kill -0` fails, no zombie) | fixed |
| N5: doctor text | `name`, `detail`, notes escaped and cut (200 / 500); contract marks them `x-fogon-untrusted` with `maxLength`; AC39e | fixed |
| N6: format characters | `is_cf` refused in `home_repo`; U+202E and U+200B cases in AC40d | fixed |

**N2 residual, accepted.** The Architect declined `O_NOFOLLOW | O_NONBLOCK` because it needs `libc` as a new direct
production dependency (D39). I agree it is not worth a D39 question. The remaining window is a FIFO swapped in
between `symlink_metadata` and `open`, inside the human's home, which the agents' user (D32) cannot write. Its
effect is one blocked blocking thread, while the request still answers at the 5 s deadline. No credential or file
content is exposed. Note that a thread blocked on a FIFO `open` does not "end on its own" as the spec says: it
stays blocked until a writer opens the FIFO. That is acceptable at this exposure.

**Non-blocking, new.** The scp-like form keeps its `?`/`#` part (`host:o/r?u=https://x`). That is safe for the
credential, since the user is removed, and cutting it would break local paths holding `#`. No change asked.

**What I will check at `security_review`** (lessons e6, e3): the exact lines of the group kill and the wait after
it, the `take` bound and the inode compare in the `.git/config` reader, the `spawn_blocking` deadline, the escape
and cuts of `name`/`detail`/notes, that `redact_userinfo` and `strip_remote_url` really share the helper, and that
the generated check covers the listed characters.

## Pass 1 (`291cda9`)

Gate: `design_review`. Result: **rejected** (1 blocking, 6 non-blocking). Reviewed `.fogon/specs/FOGO-95.md`,
`.fogon/contracts/fogond.yaml` (C8 operations and schemas) and the FOGO-85 changes at `291cda9`, against `develop`
(`repo_url.rs`, `lookup.rs`, `doctor.rs`, `ports.rs`) and FOGO-85's design review (N1 is carried here).

## Threat model

| Asset / boundary | Threat | Control in the spec | Verdict |
| --- | --- | --- | --- |
| API (all four routes) | Browser page, CSRF, DNS rebinding | C1's request checks; inspect is a JSON `POST` | ok |
| Local filesystem | Traversal, symlink escape, reading secrets under `$HOME` | `canonicalize(path) == path`, strictly under canonical `$HOME`, `symlink_metadata` only, only `.git/config` read (regular, ≤ 64 KiB), no `git` process, path never echoed (AC40a, AC40b) | ok (N2, N3) |
| Daemon availability | FIFO or huge file in the folder, a hung `gh`, concurrent doctor floods | FIFOs never opened, 64 KiB cap, `gh` killed at 10 s, one doctor and one check at a time (AC39c) | ok (N2, N4) |
| GitHub session | Token in `gh` output, `gh` reading a hostile environment | Exit code only, stdout/stderr `/dev/null`, environment cleared to four variables, absolute path from absolute `PATH` entries (AC39, AC39a) | ok (N4) |
| Multica token | Leak through `setup/orchestrator` or logs | Only presence reported, value dropped at once (AC39d) | ok |
| Credential in `origin` (N1) | Leak through `home_repo` | `strip_remote_url` | **F1** |
| Human's screen | Untrusted text: `.git/config` URL, Multica runtime names and error text | `x-fogon-untrusted`, control characters refused in the URL, `detail`/`notes` escaped | ok (N5, N6) |
| Project match | A hostile repo claims a factory project's `origin` | Read-only here; W6 must not trust it (out of C8) | ok |

## Blocking finding

**F1. `strip_remote_url` leaks credential parts for some URLs, against N1's "never a credential".** Spec
Decision 4 (`strip_remote_url`); AC40c, AC40d; contract `FolderInspection.home_repo`.

- The scheme form is chosen by "the URL has `://`" anywhere, and the query/fragment is cut **before** the userinfo is
  removed. Two consequences:
  - A `?` or `#` inside the userinfo cuts the URL before its `@`, so nothing is stripped:
    `https://u:pa#ss@host/o/r` → `https://u:pa`; `https://u:pa?ss@host/o/r` → `https://u:pa`.
  - A `://` after the `@` (in an scp-like URL's trailing part) selects the scheme branch, the cut removes the `://`,
    and the rule "between `://` and the last `@` of what remains" has nothing to apply to:
    `user:tok@host:o/r?u=https://x` → `user:tok@host:o/r`.
- `.git/config` is untrusted and written by hand as often as by git, so such values occur (a hand-typed password
  with `?` or `#`). The generated check in AC40d only puts `@` and `/` inside the userinfo, so it would pass while
  the leak stays.
- `redact_userinfo` (`crates/fogon-core/src/shared/domain/repo_url.rs:63`) has the same order; the spec cites it as
  the model.
- **Expected fix (spec and AC):**
  1. The scheme form is chosen only by a scheme prefix at the start: `^[A-Za-z][A-Za-z0-9+.-]*://`. Anything else
     takes the scp-like/local branch.
  2. In the scheme form, first remove everything between the `://` and the **last `@` of the whole URL**, then cut
     from the first `?` or `#`. Worst case it over-strips (an `@` in the query drops the host), which is safe.
  3. AC40d table adds: `https://u:pa#ss@host/o/r`, `https://u:pa?ss@host/o/r` and
     `user:tok@host:o/r?u=https://x`, none containing `pa`, `ss` or `tok`. The generated check adds userinfo forms
     holding `?`, `#` and `://`, and queries/fragments holding `@` and `://`.

## Non-blocking findings (I will check them at `security_review`)

- **N1. Fix `redact_userinfo` the same way** (pre-existing, `fogon init` shows its output to the human only). Not
  required in C8, but if `strip_remote_url` gets the new order, sharing it avoids two diverging rules.
- **N2. Close the check-then-read gap on `.git/config` cheaply.** Open it with `O_NOFOLLOW | O_NONBLOCK`, `fstat` the
  open descriptor (regular file, ≤ 64 KiB) and read at most 64 KiB + 1 bytes (`take`), refusing if more. Then a swap
  to a link or a FIFO, or a file that grows after the check, cannot block or overrun the read. The accepted residual
  race then becomes only "which file's entries were looked at".
- **N3. Run inspect's filesystem calls on a blocking thread** (`spawn_blocking`), like the setup check. A path in
  iCloud Drive or a network mount under `$HOME` can make `canonicalize` or `symlink_metadata` slow and would
  otherwise stall the async runtime. If `$HOME` is unset or cannot be canonicalized at start, every inspect is
  `400 invalid_path` (fail closed); say so in the spec.
- **N4. The `gh` kill.** The 10 s limit is measured with `Instant` in the daemon (not by `gh`); after the kill the
  child is waited for (no zombie). Spawn `gh` in its own process group and kill the group: on macOS `gh`'s keyring
  library can read the token through `/usr/bin/security`, a child that the kill of `gh` alone would orphan. Add the grandchild case to
  AC39a if cheap (a stub that starts `sleep` and waits).
- **N5. Escape and bound the doctor's `name` too.** `name` holds Multica runtime names (`runtime {name} ({id})`,
  `doctor.rs:163,219`) but only `detail` and `notes` are escaped, and `name` is not marked `x-fogon-untrusted` in
  `DoctorReport`. Escape it like `detail`, mark it untrusted, and cut `detail` to a fixed length
  (`UnexpectedResponse(String)` and `Unreachable(String)` carry upstream text).
- **N6. Refuse format characters in `home_repo`.** `strip_remote_url` refuses control and whitespace characters, but
  not Unicode format characters (`is_cf`: bidi overrides, zero-width), which can make a URL on the screen read as
  another repo. Return `None` for them too and add one to the AC40d table.

## Checked and fine

- No new external dependency; `fogon-daemon` → `fogon-host-runtime` path dependency is an entry point using an
  adapter, allowed by the architecture rules.
- `lookup::find` ignores relative `PATH` entries and requires an executable regular file.
- `gh auth status` is a built-in command: aliases and extensions cannot replace it; with stdout not a terminal and
  `GH_PROMPT_DISABLED=1` no pager, browser or prompt runs. Clearing `GH_TOKEN`/`GH_CONFIG_DIR` is intended (it matches
  what the pass will see).
- The path is never repeated in error messages; `io::Error` text is not passed through.
- N1 of FOGO-85 is carried into this issue's scope and ACs (AC40c, AC40d), as the parent's verdict required.
- The FOGO-85 notes for other parts (N2 CH1, N3 app, N4 C5, N5 W5, N6 G1) do not belong to C8.
