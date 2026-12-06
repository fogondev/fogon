# FOGO-52 security review (CISO)

Gate: `security_review`. Pull request #46 (`fogon/FOGO-52` -> `develop`), head `2146718`. Reviewed against the
threat model in `.fogon/reviews/FOGO-47-design.md` (T6, T7, N5) and the "Security (for the CISO)" section of
`.fogon/specs/FOGO-47.md` (trust boundary 4).

**Result: rejected.** One blocking finding, three non-blocking.

## Scanners (CI, `security` workflow)

Run `47674411211`, head `21467184`, conclusion `success`:

| Scanner | Job | Outcome |
| --- | --- | --- |
| gitleaks | 146160752907 | pass |
| semgrep (`p/default`) | 146160752615 | pass |
| trivy | 146160753239 | pass |

No high or critical result to explain. The `ci` run `47674411113` (lint, test, coverage, deny, architecture) is
green too.

## Review against the threat model

| # | Threat | What the diff does | Verdict |
| --- | --- | --- | --- |
| T6 | Untrusted local repo (`--project`) | `git -C <path> rev-parse --show-cdup` and `git -C <path> remote get-url origin`, through `Command` (no shell), stdin and stderr null, no secret in args or env. Neither subcommand runs hooks or `core.fsmonitor`. `-C` takes the path as its value, so a path starting with `-` is not an option. | ok |
| T6 | Untrusted `origin` text | `derive_project` checks it with `check_repo_url` (https only, no userinfo, no control characters or whitespace, no query/fragment); the name is validated as a `Name`; the URL reaches `factory.yaml` only through `render_factory` and is re-validated by `load_factory` | ok, except **B1** (error text) |
| T7 | Probing agent CLIs | `CliProbe` uses `is_file()` (a stat) on `.credentials.json` / `auth.json` and only the non-emptiness of `CLAUDE_CODE_OAUTH_TOKEN`; no content is read and no CLI is run (stub-marker tests in the adapter and the binary) | ok (see S2) |
| T5 | YAML injection | Project name, URL and `memory.repo` all go through `render_factory` + `load_factory`; the interactive project name is parsed as a `Name` | ok |
| — | Order of operations | `--project` clones are checked before the token is stored, before any request and before any write (criterion 23 test asserts empty store, zero requests, no file) | ok |
| — | `fogon init project` offer | Reuses `init_project::run` with its own plan and confirmation (`yes: false`), so its symlink protections (N2) apply unchanged | ok |
| — | New dependencies | None: `Cargo.lock` and every `Cargo.toml` unchanged | ok |

## Findings

### B1 (blocking): the rejected `origin` URL is printed with its credentials

- **Where:** `crates/fogon-core/src/factory/application/init_projects.rs`, `derive_project` (`ProjectError::BadUrl { url:
  quote(url), .. }`), printed by `crates/fogon-cli/src/init.rs` `add_project` (`{shown}: {error}`).
- **Impact:** a clone whose `origin` embeds a credential is a common setup: `https://<PAT>@github.com/acme/web`,
  `https://x-access-token:<token>@github.com/...`, and GitLab CI's own clones, `https://gitlab-ci-token:<job
  token>@gitlab.com/...`. `check_repo_url` correctly refuses them ("must not have user info"), but the error message
  quotes the whole URL, so the token goes to stderr, the terminal scrollback and, in the non-interactive path
  (`--project` in CI), the job log. `quote` truncates at 64 characters, which still shows a full GitHub PAT
  (`https://ghp_<36>@github.com` is 59 characters). The credential printed is exactly the one that made the check
  fail.
- **Expected fix:** never print the userinfo of an untrusted URL. In `derive_project` (or in a small helper next to
  `check_repo_url`, reusable by `adopt`), replace everything between `://` and the last `@` of the host part with
  `***` before quoting (`https://***@github.com/acme/web`). Add a test in criterion 23's binary test: a clone whose
  `origin` is `https://<distinctive token>@github.com/acme/web` exits 2 with `must not have user info`, and the token
  appears in neither stdout nor stderr. A unit test in `fogon-core` for the redaction.

### S1 (non-blocking, N5 not done): the agent CLI token leak test

The design review asked AC 24 to set `CLAUDE_CODE_OAUTH_TOKEN` to a distinctive value and assert it appears in no
output and no file under `HOME`. The binary test sets it to `"x"` and checks no leak. The code reads only its
non-emptiness, so there is no leak today; the test keeps it that way. Expected: use a distinctive value and assert
its absence from stdout, stderr and `factory.yaml`, as the Multica token test does. Worth doing in the same fix.

### S2 (hygiene): `git` and the CLIs are found through `PATH`

`git_origin` runs `git` through `PATH`, like `hostname` (S4 of FOGO-51). Only a same-user attacker can plant it, and
it receives no secret, so the impact is low. No change asked; recorded for consistency.

### S3 (hygiene): an invalid interactive `memory.repo` answer is caught late

The interactive answer to "Repository of the factory memory" is only validated by `load_factory` after every other
question, where it ends `init` with an error. Not a security issue (the value never reaches the file unchecked);
checking it with `check_repo_url` at the prompt and asking again would be kinder.

## Not verified

The interactive path in a real pseudo-terminal (`script`), as the Developer reported. My role cannot run it either;
the human should run `fogon init` under `script` once before merging, as requested on the issue.

## Re-review 1: head `eda52ac` (fix commit `9981208`)

**Result: approved.** Zero blocking findings; one new non-blocking.

Scanners: `security` run `47675108868` on `eda52ac`, conclusion `success`: gitleaks job 146162977252 pass, semgrep
job 146162977269 pass, trivy job 146162977087 pass (run `47674919816` on `9981208` also `success`). The `ci` run
`47675108839` is green. No new dependency (`Cargo.lock` and `Cargo.toml` files unchanged).

| Finding | Fix | Verdict |
| --- | --- | --- |
| B1 | `redact_userinfo` in `fogon-core` `repo_url.rs` replaces everything before the last `@` of the authority with `***`; `derive_project` quotes only the redacted URL in both `BadUrl` and `BadName`. A unit test covers PAT, `user:pass`, `gitlab-ci-token`, scp-like and clean URLs, and the binary test of criterion 23 has a clone with a distinctive token in `origin` and asserts exit 2, `must not have user info`, and the token in neither stdout nor stderr | fixed |
| S1 | `CLAUDE_CODE_OAUTH_TOKEN` is set to a distinctive value; the test asserts it is absent from stdout, stderr and every file under `HOME` | fixed |
| S2 | No change asked | stands |
| S3 | The interactive `memory.repo` answer is checked with `check_repo_url` and asked again; the error prints only the reason, not the answer | fixed |

`--memory-repo` given as a flag is validated by `load_factory`, whose message prints only the reason, so it does not
echo a credential either.

- **S4 (hygiene):** `redact_userinfo` stops looking for `@` at the first `?` or `#`. A URL whose userinfo itself has a
  raw `?` or `#` (`https://user:pa?ss@host/x`) is not redacted, and `check_repo_url` then rejects it for the query
  and prints the start of the password. Tokens issued by GitHub and GitLab never contain these characters, and git
  needs them percent-encoded, so the risk is low. If it is touched again: look for the last `@` before the first `/`
  after the scheme instead (or redact when any `@` is present).

## Re-review 2: head `4f5edc9` (fix commit `42c2eb7`, after the human's pty run)

The human did not merge: SSH origins were refused, one wrong answer aborted `init` after the token was stored, and
two steps were numbered 4. This review covers the fix.

**Result: approved.** Zero blocking findings; S2 and S4 stand; one new non-blocking.

Scanners: `security` run `47679299879` on `4f5edc9`, conclusion `success`: gitleaks job 146176359374 pass, semgrep
job 146176359245 pass, trivy job 146176359361 pass (run `47678968549` on `42c2eb7` also `success`). The `ci` run
`47679300012` is green. No new dependency (`Cargo.lock` and `Cargo.toml` files unchanged).

| Check | Verdict |
| --- | --- |
| `ssh_to_https` keeps the same host and drops the user and SSH port; a user with a password (`ssh://git:pw@...`) is not converted and stays refused; credentials in https URLs are still refused by `check_repo_url` | ok |
| The converted URL still passes `check_repo_url` (https only, no whitespace, control characters, query or fragment), then `render_factory` + `load_factory` (T5) | ok |
| An `@` in the path (`git@github.com:a/b@evil.com`) stays in the path: `check_repo_url` takes the host up to the first `/`, so the destination is still `github.com` | ok |
| Local paths are never mistaken for SSH remotes (`C:/dir`, `a/b@c:d`, `host:a/b` return `None`; unit tests) | ok |
| `redact_userinfo` keeps only the exact user `git`; any other user or `user:password` is shown as `***` (unit tests, including `ssh://git:SECRET@`) | ok |
| Re-asking: only usage errors (exit 2) are retried, at most 3 times, only with a terminal; without one, exit 2 as before. Retried messages print the reason and the path the person typed, no secret. A failed project adds nothing to the list | ok |
| The token is still stored in step 2 before the later questions (unchanged design, spec step 2); a typo no longer discards the run | ok |

- **S5 (hygiene):** in the scp-like form the host can be an SSH alias from `~/.ssh/config` (for example
  `git@github.com-work:org/repo`), which becomes `https://github.com-work/org/repo`: a host that is not the real one.
  Today it fails later (the host does not resolve) and the URL is printed in the plan before anything is written, so
  the person can see it. If it causes confusion, warn when the converted host has no dot or contains `-` after the
  last dot, or document `git remote set-url` in the error.
